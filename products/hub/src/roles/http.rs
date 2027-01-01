//! The routes for roles.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
};
use polder_core::{accounts, audit, auth::Actor, error::ApiError, http::Body, sign_in::SignIn};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{domain::Role, store};
use crate::invitations;

#[derive(Serialize)]
struct Listed {
    key: String,
    role: Role,
}

/// The role of everybody with an account.
pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    actor.require("people:read")?;
    let items: Vec<Listed> = store::list(&pool, &actor.organisation_id)
        .await?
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
pub(super) struct NewRole {
    role: Role,
}

pub(super) async fn set(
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
    manager.require_covers(&new.role.permissions())?;
    if Role::of(&target.permissions) == new.role {
        return Ok(StatusCode::NO_CONTENT);
    }
    if new.role == Role::Member {
        store::check_admin_stays(
            &mut transaction,
            &actor.organisation_id,
            &target.person_id,
            &target.permissions,
        )
        .await?;
        // Whoever made a link can use it, so those they made end.
        invitations::end_made_by(&mut transaction, &target.person_id).await?;
    }
    store::save(&mut transaction, &target.person_id, new.role).await?;
    let details = json!({ "role": new.role });
    audit::record(&mut transaction, &actor, "role.changed", &key, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
