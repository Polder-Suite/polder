//! The routes for blocking.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
};
use polder_core::{accounts, audit, auth::Actor, error::ApiError, limits, sign_in::SignIn};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::store;
use crate::{invitations, limits::ACCOUNTS, oauth, roles};

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    actor.require("people:read")?;
    let items = store::list(&pool, &actor.organisation_id).await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

pub(super) async fn block(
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
        roles::check_admin_stays(
            &mut transaction,
            &actor.organisation_id,
            &target.person_id,
            &target.permissions,
        )
        .await?;
    }
    store::add(&mut transaction, &target.person_id, &manager.person_id).await?;
    // Also the links that they made, because whoever made one can use it.
    invitations::end_for_and_made_by(&mut transaction, &target.person_id).await?;
    oauth::end_codes(&mut transaction, &target.person_id).await?;
    let tokens_revoked =
        store::revoke_tokens(&mut transaction, &actor.organisation_id, &key).await?;
    let details = json!({ "tokens_revoked": tokens_revoked });
    audit::record(&mut transaction, &actor, "person.blocked", &key, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn unblock(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    actor.require_session("Only a person who is signed in can unblock someone")?;
    let (mut transaction, manager) =
        accounts::begin_managing(&pool, &actor, sign_in.product).await?;
    let target = accounts::find_target(&mut transaction, &actor, &manager, &key).await?;
    if store::remove(&mut transaction, &target.person_id).await? {
        audit::record(
            &mut transaction,
            &actor,
            "person.unblocked",
            &key,
            json!({}),
        )
        .await?;
        let organisation = &actor.organisation_id;
        limits::refuse_over(&mut transaction, &ACCOUNTS, &[organisation]).await?;
    }
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
