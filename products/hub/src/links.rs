//! Links to choose a password: an invitation, or a new password for someone who lost theirs.
//!
//! Whoever makes a link for someone can also use it, and so become that person.
//! That is why it has its own permission, never goes to someone with more
//! permissions than the maker, and is refused for agents.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{post, put},
};
use chrono::{DateTime, Utc};
use polder_core::{
    accounts::{
        Manager, Permissions, begin_managing, covers, end_sessions, from_names, lock,
        more_than_you_have, to_names,
    },
    audit,
    auth::{self, Actor},
    error::ApiError,
    http::Body,
    password,
    sign_in::{self, Account, SignIn},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::blocking;

const LINK_DAYS: i32 = 7;

/// These are `PUT` and not `POST` on purpose. With an `Idempotency-Key` the
/// answer to a `POST` is stored, which would keep the secret of a link.
pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route(
        "/people/{key}/sign-in-link",
        put(make_link).delete(withdraw_link),
    )
}

/// For someone who cannot sign in yet. Here an `Idempotency-Key` does nothing.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/sign-in-links/look-up", post(look_up))
        .route("/sign-in-links/use", post(use_link))
}

/// The person whose sign-in changes.
#[derive(sqlx::FromRow)]
struct Target {
    person_id: String,
    has_account: bool,
    permissions: Permissions,
    has_link: bool,
    link_permissions: Permissions,
}

/// Refuses a person who has, or is invited with, more permissions than the manager.
async fn find_target(
    connection: &mut PgConnection,
    actor: &Actor,
    manager: &Manager,
    key: &str,
) -> Result<Target, ApiError> {
    let target: Option<Target> = sqlx::query_as(
        "SELECT p.id AS person_id, a.person_id IS NOT NULL AS has_account, a.permissions,
            l.person_id IS NOT NULL AS has_link, l.permissions AS link_permissions
         FROM people p
         LEFT JOIN local_accounts a ON a.person_id = p.id
         LEFT JOIN sign_in_links l ON l.person_id = p.id AND l.expires_at > now()
         WHERE p.workspace_id = $1 AND p.key = $2",
    )
    .bind(&actor.workspace_id)
    .bind(key)
    .fetch_optional(connection)
    .await?;
    let target = target.ok_or_else(|| {
        ApiError::not_found(
            format!("There is no person {key:?}"),
            "Look up the key with GET /v1/people",
        )
    })?;
    let is_allowed = if target.has_account {
        covers(&manager.permissions, &target.permissions)
    } else {
        !target.has_link || covers(&manager.permissions, &target.link_permissions)
    };
    if is_allowed {
        Ok(target)
    } else {
        Err(more_than_you_have())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewLink {
    /// Needed for a new account, and refused for one that exists.
    permissions: Option<Vec<String>>,
}

async fn make_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewLink>,
) -> Result<Json<Value>, ApiError> {
    let (mut transaction, manager) = begin_managing(&pool, &actor, sign_in.product).await?;
    let target = find_target(&mut transaction, &actor, &manager, &key).await?;
    if blocking::is_blocked(&mut transaction, &target.person_id).await? {
        return Err(ApiError::conflict(
            "person_blocked",
            "This person is blocked",
            "Unblock them first before making a link",
        ));
    }
    let permissions = match (new.permissions, target.has_account) {
        (Some(names), false) => {
            let permissions = from_names(names, sign_in.product)?;
            manager.require_covers(&permissions)?;
            permissions
        }
        (None, true) => None,
        (None, false) => {
            return Err(ApiError::invalid(
                "This person has no account yet, so the link needs permissions",
                "Send permissions, for example [\"people:read\"] or [\"all\"]",
            ));
        }
        (Some(_), true) => {
            return Err(ApiError::conflict(
                "has_account",
                "This person can already sign in, and keeps the same permissions",
                "Leave out permissions to make a link for a new password",
            ));
        }
    };
    // Otherwise a stolen session could get around the current password. A token
    // may, because that is the way back in for whoever runs the server.
    if actor.is_session && target.person_id == manager.person_id {
        return Err(ApiError::invalid(
            "You cannot make a link for yourself",
            "Change your password with PUT /v1/session/password",
        ));
    }
    let secret = auth::new_secret()?;
    let expires_at: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO sign_in_links (person_id, hash, is_reset, permissions, made_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(days => $6))
         ON CONFLICT (person_id) DO UPDATE
         SET hash = excluded.hash, is_reset = excluded.is_reset,
             permissions = excluded.permissions, made_by = excluded.made_by,
             expires_at = excluded.expires_at
         RETURNING expires_at",
    )
    .bind(&target.person_id)
    .bind(auth::hash(&secret))
    .bind(target.has_account)
    .bind(&permissions)
    .bind(&manager.person_id)
    .bind(LINK_DAYS)
    .fetch_one(&mut *transaction)
    .await?;
    let (action, details) = if target.has_account {
        ("password_link.made", json!({ "expires_at": expires_at }))
    } else {
        let permissions = to_names(&permissions);
        (
            "invitation.made",
            json!({ "expires_at": expires_at, "permissions": permissions }),
        )
    };
    audit::record(&mut transaction, &actor, action, &key, details).await?;
    transaction.commit().await?;
    Ok(Json(json!({ "secret": secret, "expires_at": expires_at })))
}

async fn withdraw_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    let (mut transaction, manager) = begin_managing(&pool, &actor, sign_in.product).await?;
    let target = find_target(&mut transaction, &actor, &manager, &key).await?;
    if !target.has_link {
        return Err(ApiError::not_found(
            "This person has no open link",
            "It may be used, withdrawn or expired already",
        ));
    }
    delete_link(&mut transaction, &target.person_id).await?;
    audit::record(&mut transaction, &actor, "link.withdrawn", &key, json!({})).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn delete_link(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sign_in_links WHERE person_id = $1")
        .bind(person_id)
        .execute(connection)
        .await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Secret {
    secret: String,
}

#[derive(sqlx::FromRow)]
struct Link {
    workspace_id: String,
    workspace: String,
    key: String,
    name: String,
    is_reset: bool,
    expires_at: DateTime<Utc>,
}

async fn find_link(pool: &PgPool, hash: &[u8]) -> Result<Option<Link>, sqlx::Error> {
    sqlx::query_as(
        "SELECT w.id AS workspace_id, w.name AS workspace, p.key, p.name, l.is_reset, l.expires_at
         FROM sign_in_links l
         JOIN people p ON p.id = l.person_id
         JOIN workspaces w ON w.id = p.workspace_id
         WHERE l.hash = $1 AND l.expires_at > now()",
    )
    .bind(hash)
    .fetch_optional(pool)
    .await
}

/// One answer for every link that does not work, so that it tells nothing.
fn not_valid(sign_in: &SignIn) -> Result<Response, ApiError> {
    // Only links that do not work count, so a stranger cannot block one that does.
    // That is safe because the secret is far too long to guess.
    match sign_in.count_wrong(b"link") {
        Some(refusal) => Ok(refusal),
        None => Err(ApiError::not_found(
            "This link does not work",
            "It may be used, withdrawn or too old. Ask for a new one.",
        )),
    }
}

/// The secret is in the body, because servers and proxies log addresses.
async fn look_up(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(Secret { secret }): Body<Secret>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let Some(link) = find_link(&pool, &auth::hash(&secret)).await? else {
        return not_valid(&sign_in);
    };
    Ok(Json(json!({
        "workspace": { "name": link.workspace },
        "person": { "key": link.key, "name": link.name },
        "is_reset": link.is_reset,
        "expires_at": link.expires_at,
    }))
    .into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UseLink {
    secret: String,
    password: String,
}

async fn use_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(new): Body<UseLink>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let hash = auth::hash(&new.secret);
    // Checked before the password is hashed, which is a lot of work.
    let Some(link) = find_link(&pool, &hash).await? else {
        return not_valid(&sign_in);
    };
    password::check_length(&new.password)?;
    let password_hash = password::hash(new.password).await?;

    let mut transaction = pool.begin().await?;
    lock(&mut transaction, &link.workspace_id).await?;
    // Of two uses at once, only one finds the link to delete.
    let used: Option<(String, Permissions)> = sqlx::query_as(
        "DELETE FROM sign_in_links WHERE hash = $1 AND expires_at > now()
         RETURNING person_id, permissions",
    )
    .bind(&hash)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some((person_id, permissions)) = used else {
        return not_valid(&sign_in);
    };
    if blocking::is_blocked(&mut transaction, &person_id).await? {
        return not_valid(&sign_in);
    }
    // Each only does its own part. A link for a new password can never make an
    // account, and an invitation never changes one that exists.
    let saved: Option<Permissions> = if link.is_reset {
        sqlx::query_scalar(
            "UPDATE local_accounts SET password_hash = $2 WHERE person_id = $1
             RETURNING permissions",
        )
        .bind(&person_id)
        .bind(&password_hash)
        .fetch_optional(&mut *transaction)
        .await?
    } else {
        sqlx::query_scalar(
            "INSERT INTO local_accounts (person_id, password_hash, permissions)
             VALUES ($1, $2, $3) ON CONFLICT (person_id) DO NOTHING RETURNING permissions",
        )
        .bind(&person_id)
        .bind(&password_hash)
        .bind(&permissions)
        .fetch_optional(&mut *transaction)
        .await?
    };
    let Some(permissions) = saved else {
        return not_valid(&sign_in);
    };
    end_sessions(&mut transaction, &link.workspace_id, &link.key, None).await?;
    let account = Account {
        person_id,
        workspace_id: link.workspace_id,
        permissions,
    };
    let (actor, secret) =
        sign_in::start_session(&mut transaction, &sign_in, account, &link.key).await?;
    let action = if link.is_reset {
        "password.reset"
    } else {
        "account.made"
    };
    audit::record(&mut transaction, &actor, action, &link.key, json!({})).await?;
    transaction.commit().await?;
    sign_in::signed_in(&pool, &sign_in, StatusCode::OK, &actor, &secret).await
}
