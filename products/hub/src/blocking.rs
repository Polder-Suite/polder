//! Blocking and unblocking people in Polder Hub.
//!
//! Blocking stops new sign-ins in Hub immediately and revokes the person's sessions and
//! personal/agent tokens here. Products check Hub periodically and revoke the
//! person's sessions and personal/agent tokens there too.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
};
use chrono::{DateTime, Utc};
use polder_core::{
    accounts::{self, Permissions},
    audit,
    auth::Actor,
    error::ApiError,
    sign_in::SignIn,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/people/blocked", get(list))
        .route("/people/{key}/block", put(block).delete(unblock))
}

#[derive(Serialize, sqlx::FromRow)]
struct Blocked {
    key: String,
    blocked_at: DateTime<Utc>,
}

async fn list(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.require("people:read")?;
    let items: Vec<Blocked> = sqlx::query_as(
        "SELECT p.key, b.blocked_at
         FROM blocked_people b
         JOIN people p ON p.id = b.person_id
         WHERE p.organisation_id = $1
         ORDER BY p.key",
    )
    .bind(&actor.organisation_id)
    .fetch_all(&pool)
    .await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

async fn check_admin_stays(
    connection: &mut PgConnection,
    organisation_id: &str,
    person_id: &str,
    permissions: &Permissions,
) -> Result<(), ApiError> {
    let is_admin = permissions.is_none();
    if !is_admin {
        return Ok(());
    }
    let another_stays: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM local_accounts a
            JOIN people p ON p.id = a.person_id
            -- Without GitHub they cannot sign in.
            JOIN github_accounts g ON g.person_id = p.id
            LEFT JOIN blocked_people b ON b.person_id = p.id
            WHERE p.organisation_id = $1 AND p.id <> $2
              AND a.permissions IS NULL AND b.person_id IS NULL)",
    )
    .bind(organisation_id)
    .bind(person_id)
    .fetch_one(connection)
    .await?;
    if another_stays {
        Ok(())
    } else {
        Err(ApiError::conflict(
            "last_account",
            "Nobody else can manage all accounts",
            "Give someone else all permissions first",
        ))
    }
}

async fn block(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    actor.require_session("Only a person who is signed in can block someone")?;
    if actor.person()? == key {
        return Err(ApiError::conflict(
            "cannot_block_self",
            "You cannot block yourself",
            "Ask another administrator to block this account",
        ));
    }
    let (mut transaction, manager) =
        accounts::begin_managing(&pool, &actor, sign_in.product).await?;
    let target = accounts::find_target(&mut transaction, &actor, &manager, &key).await?;
    if target.has_account {
        check_admin_stays(
            &mut transaction,
            &actor.organisation_id,
            &target.person_id,
            &target.permissions,
        )
        .await?;
    }
    sqlx::query(
        "INSERT INTO blocked_people (person_id, blocked_by)
         VALUES ($1, $2)
         ON CONFLICT (person_id) DO NOTHING",
    )
    .bind(&target.person_id)
    .bind(&manager.person_id)
    .execute(&mut *transaction)
    .await?;
    // Also the links that they made, because whoever made one can use it.
    sqlx::query("DELETE FROM sign_in_links WHERE person_id = $1 OR made_by = $1")
        .bind(&target.person_id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("DELETE FROM sign_in_codes WHERE person_id = $1")
        .bind(&target.person_id)
        .execute(&mut *transaction)
        .await?;
    // Ends sessions and revokes personal and agent tokens. Service tokens have no person_key.
    let revoked: Vec<bool> = sqlx::query_scalar(
        "UPDATE tokens SET revoked_at = now()
         WHERE organisation_id = $1 AND person_key = $2 AND revoked_at IS NULL
         RETURNING is_session",
    )
    .bind(&actor.organisation_id)
    .bind(&key)
    .fetch_all(&mut *transaction)
    .await?;
    let tokens_revoked = revoked.iter().filter(|is_session| !**is_session).count();
    let details = json!({ "tokens_revoked": tokens_revoked });
    audit::record(&mut transaction, &actor, "person.blocked", &key, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unblock(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    actor.require_session("Only a person who is signed in can unblock someone")?;
    let (mut transaction, manager) =
        accounts::begin_managing(&pool, &actor, sign_in.product).await?;
    let target = accounts::find_target(&mut transaction, &actor, &manager, &key).await?;
    let removed = sqlx::query("DELETE FROM blocked_people WHERE person_id = $1")
        .bind(&target.person_id)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
    if removed > 0 {
        audit::record(
            &mut transaction,
            &actor,
            "person.unblocked",
            &key,
            json!({}),
        )
        .await?;
    }
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn is_blocked(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM blocked_people WHERE person_id = $1)")
        .bind(person_id)
        .fetch_one(connection)
        .await
}
