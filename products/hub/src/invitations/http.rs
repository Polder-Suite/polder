//! The routes to make, withdraw and look at a link.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use polder_core::{
    accounts::{begin_managing, to_names},
    audit,
    auth::{self, Actor},
    error::ApiError,
    http::Body,
    limits,
    sign_in::SignIn,
    workspaces::{self, Workspace},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{domain::not_valid, store};
use crate::{Terms, blocking, limits::ACCOUNTS, provider, roles::Role};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewLink {
    /// The role of a new account. An account that exists keeps what it may do and where
    /// it is a member, so for one both are ignored.
    #[serde(default)]
    role: Role,
    /// The keys of the workspaces that the person becomes a member of. Left out with one
    /// workspace that is not archived, it is that one.
    workspaces: Option<Vec<String>>,
}

pub(super) async fn make_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewLink>,
) -> Result<Json<Value>, ApiError> {
    let (mut transaction, manager) = begin_managing(&pool, &actor, sign_in.product).await?;
    let provider = provider::current(&sign_in)?;
    let target =
        store::find_target(&mut transaction, &actor, &manager, &key, provider.id()).await?;
    if blocking::is_blocked(&mut transaction, &target.person_id).await? {
        return Err(ApiError::conflict(
            "person_blocked",
            "This person is blocked",
            "Unblock them first before making a link",
        ));
    }
    if target.is_linked {
        return Err(ApiError::conflict(
            "has_account",
            format!("This person logs in with {} already", provider.name()),
            "An invitation is only for someone who does not. Add a new person to invite.",
        ));
    }
    let (permissions, invited_to) = if target.has_account {
        // Nothing of the link counts. `find_target` checked what the account may do.
        (Some(Vec::new()), Vec::new())
    } else {
        let permissions = new.role.permissions();
        manager.require_covers(&permissions)?;
        let invited_to = find_workspaces(&mut transaction, &actor, new.workspaces).await?;
        (permissions, invited_to)
    };
    let secret = auth::new_secret()?;
    let expires_at =
        store::save(&mut transaction, &target, &secret, &permissions, &manager).await?;
    limits::refuse_over(&mut transaction, &ACCOUNTS, &[&actor.organisation_id]).await?;
    store::save_workspaces(
        &mut transaction,
        &actor.organisation_id,
        &target,
        &invited_to,
    )
    .await?;
    let keys: Vec<&str> = invited_to.iter().map(|found| found.key.as_str()).collect();
    let details = json!({
        "expires_at": expires_at,
        "permissions": to_names(&permissions),
        "workspaces": keys,
    });
    audit::record(&mut transaction, &actor, "invitation.made", &key, details).await?;
    transaction.commit().await?;
    Ok(Json(json!({ "secret": secret, "expires_at": expires_at })))
}

async fn find_workspaces(
    connection: &mut PgConnection,
    actor: &Actor,
    keys: Option<Vec<String>>,
) -> Result<Vec<Workspace>, ApiError> {
    let Some(keys) = keys else {
        let mut open = workspaces::list(connection, actor).await?;
        open.retain(|workspace| !workspace.archived);
        if open.len() > 1 {
            open.clear();
        }
        return Ok(open);
    };
    let mut found = Vec::new();
    for key in keys {
        let workspace = workspaces::find(connection, actor, &key).await?;
        workspaces::check_open(&workspace)?;
        found.push(workspace);
    }
    Ok(found)
}

/// Who has an account but cannot sign in until they accept an invitation.
pub(super) async fn unlinked(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    actor.require("people:read")?;
    let provider = provider::current(&sign_in)?.id();
    let items = store::unlinked(&pool, &actor.organisation_id, provider).await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

pub(super) async fn withdraw_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    let (mut transaction, manager) = begin_managing(&pool, &actor, sign_in.product).await?;
    let provider = provider::current(&sign_in)?;
    let target =
        store::find_target(&mut transaction, &actor, &manager, &key, provider.id()).await?;
    if !target.has_link {
        return Err(ApiError::not_found(
            "This person has no open link",
            "It may be used, withdrawn or expired already",
        ));
    }
    store::withdraw(&mut transaction, &target.person_id).await?;
    audit::record(&mut transaction, &actor, "link.withdrawn", &key, json!({})).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Secret {
    secret: String,
}

/// The secret is in the body, because servers and proxies log addresses.
pub(super) async fn look_up(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    Extension(terms): Extension<Arc<Option<Terms>>>,
    headers: HeaderMap,
    Body(Secret { secret }): Body<Secret>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let Some(link) = store::look_up(&pool, &secret).await? else {
        // Only links that do not work count, so a stranger cannot block one that does.
        // That is safe because the secret is far too long to guess.
        return sign_in.count_wrong(b"link").ok_or_else(not_valid);
    };
    Ok(Json(json!({
        "organisation": { "name": link.organisation },
        "person": { "key": link.key, "name": link.name },
        "expires_at": link.expires_at,
        // To accept before the account is made, or null.
        "terms": *terms,
    }))
    .into_response())
}
