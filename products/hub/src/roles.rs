//! The role of a person in an organisation: admin or member. Hub keeps it in their
//! account. An admin is who may manage accounts, and there is always one.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
};
use polder_core::{
    accounts::{self, Permissions},
    audit,
    auth::Actor,
    error::ApiError,
    http::Body,
    sign_in::SignIn,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/people/roles", get(list))
        .route("/people/{key}/role", put(set))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Role {
    Admin,
    #[default]
    Member,
}

impl Role {
    /// What the account of someone with this role has in Hub.
    pub(crate) fn permissions(self) -> Permissions {
        match self {
            Self::Admin => None,
            Self::Member => Some(vec![crate::USE.to_owned()]),
        }
    }

    fn of(permissions: &Permissions) -> Self {
        if is_admin(permissions) {
            Self::Admin
        } else {
            Self::Member
        }
    }
}

fn is_admin(permissions: &Permissions) -> bool {
    accounts::covers(permissions, &Some(vec!["accounts:write".to_owned()]))
}

/// Refuses to block or demote the last admin. `permissions` are what the person has.
/// The caller holds the lock on the organisation.
pub(crate) async fn check_admin_stays(
    connection: &mut PgConnection,
    organisation_id: &str,
    person_id: &str,
    permissions: &Permissions,
) -> Result<(), ApiError> {
    if !is_admin(permissions) {
        return Ok(());
    }
    // Someone with all permissions is only replaced by someone who has them too.
    let another_stays: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM local_accounts a
            JOIN people p ON p.id = a.person_id
            -- Without GitHub they cannot sign in.
            JOIN github_accounts g ON g.person_id = p.id
            LEFT JOIN blocked_people b ON b.person_id = p.id
            WHERE p.organisation_id = $1 AND p.id <> $2 AND b.person_id IS NULL
              AND (a.permissions IS NULL OR ($3 AND 'accounts:write' = ANY (a.permissions))))",
    )
    .bind(organisation_id)
    .bind(person_id)
    .bind(permissions.is_some())
    .fetch_one(connection)
    .await?;
    if another_stays {
        Ok(())
    } else {
        Err(ApiError::conflict(
            "last_account",
            "Nobody else can manage all accounts",
            "Make someone else an admin first",
        ))
    }
}

#[derive(Serialize)]
struct Listed {
    key: String,
    role: Role,
}

/// The role of everybody with an account.
async fn list(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.require("people:read")?;
    let found: Vec<(String, Permissions)> = sqlx::query_as(
        "SELECT p.key, a.permissions FROM people p
         JOIN local_accounts a ON a.person_id = p.id
         WHERE p.organisation_id = $1
         ORDER BY p.key",
    )
    .bind(&actor.organisation_id)
    .fetch_all(&pool)
    .await?;
    let items: Vec<Listed> = found
        .into_iter()
        .map(|(key, permissions)| Listed {
            key,
            role: Role::of(&permissions),
        })
        .collect();
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewRole {
    role: Role,
}

async fn set(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewRole>,
) -> Result<StatusCode, ApiError> {
    actor.require_session("Only a person who is signed in can change a role")?;
    let (mut transaction, manager) =
        accounts::begin_managing(&pool, &actor, sign_in.product).await?;
    let target = accounts::find_target(&mut transaction, &actor, &manager, &key).await?;
    if !target.has_account {
        return Err(ApiError::not_found(
            "This person has no account",
            "Invite them with the role that you want",
        ));
    }
    let permissions = new.role.permissions();
    manager.require_covers(&permissions)?;
    if Role::of(&target.permissions) == new.role {
        return Ok(StatusCode::NO_CONTENT);
    }
    if new.role == Role::Member {
        check_admin_stays(
            &mut transaction,
            &actor.organisation_id,
            &target.person_id,
            &target.permissions,
        )
        .await?;
        // Whoever made a link can use it, so those they made end.
        sqlx::query("DELETE FROM sign_in_links WHERE made_by = $1")
            .bind(&target.person_id)
            .execute(&mut *transaction)
            .await?;
    }
    sqlx::query("UPDATE local_accounts SET permissions = $2 WHERE person_id = $1")
        .bind(&target.person_id)
        .bind(&permissions)
        .execute(&mut *transaction)
        .await?;
    let details = json!({ "role": new.role });
    audit::record(&mut transaction, &actor, "role.changed", &key, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
