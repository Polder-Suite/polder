//! Invitations: a link that lets whoever opens it continue with GitHub as a person who has
//! no GitHub account linked. That is someone new, or someone with an account from before
//! GitHub was the only way in. An account that exists keeps its permissions.
//!
//! Whoever makes a link for someone can also use it, and so become that person.
//! That is why it has its own permission, never goes to someone with more
//! permissions than the maker, and is refused for agents.

use std::sync::Arc;

use crate::Terms;
use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use chrono::{DateTime, Utc};
use polder_core::{
    accounts::{Manager, Permissions, begin_managing, covers, more_than_you_have, to_names},
    audit,
    auth::{self, Actor},
    error::ApiError,
    http::Body,
    sign_in::SignIn,
    workspaces::{self, Workspace},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{blocking, roles::Role};

const LINK_DAYS: i32 = 7;

/// These are `PUT` and not `POST` on purpose. With an `Idempotency-Key` the
/// answer to a `POST` is stored, which would keep the secret of a link.
pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/people/without-github", get(without_github))
        .route(
            "/people/{key}/sign-in-link",
            put(make_link).delete(withdraw_link),
        )
}

/// For someone who cannot sign in yet. Here an `Idempotency-Key` does nothing.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new().route("/sign-in-links/look-up", post(look_up))
}

/// The person an invitation is for.
#[derive(sqlx::FromRow)]
struct Target {
    person_id: String,
    has_account: bool,
    account_permissions: Permissions,
    has_github: bool,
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
        "SELECT p.id AS person_id, a.person_id IS NOT NULL AS has_account,
            a.permissions AS account_permissions,
            EXISTS (SELECT 1 FROM github_accounts g WHERE g.person_id = p.id) AS has_github,
            l.person_id IS NOT NULL AS has_link, l.permissions AS link_permissions
         FROM people p
         LEFT JOIN local_accounts a ON a.person_id = p.id
         LEFT JOIN sign_in_links l ON l.person_id = p.id AND l.expires_at > now()
         WHERE p.organisation_id = $1 AND p.key = $2 AND p.deleted_at IS NULL",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .fetch_optional(connection)
    .await?;
    let target = target.ok_or_else(|| {
        ApiError::not_found(
            format!("There is no person {key:?}"),
            "Look up the key with GET /v1/people",
        )
    })?;
    let account_is_covered =
        !target.has_account || covers(&manager.permissions, &target.account_permissions);
    let link_is_covered =
        !target.has_link || covers(&manager.permissions, &target.link_permissions);
    if account_is_covered && link_is_covered {
        Ok(target)
    } else {
        Err(more_than_you_have())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewLink {
    /// The role of a new account. An account that exists keeps what it may do and where
    /// it is a member, so for one both are ignored.
    #[serde(default)]
    role: Role,
    /// The keys of the workspaces that the person becomes a member of. Left out with one
    /// workspace that is not archived, it is that one.
    workspaces: Option<Vec<String>>,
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
    if target.has_github {
        return Err(ApiError::conflict(
            "has_account",
            "This person logs in with GitHub already",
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
    let expires_at: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO sign_in_links (person_id, hash, permissions, made_by, expires_at)
         VALUES ($1, $2, $3, $4, now() + make_interval(days => $5))
         ON CONFLICT (person_id) DO UPDATE
         SET hash = excluded.hash,
             permissions = excluded.permissions, made_by = excluded.made_by,
             expires_at = excluded.expires_at
         RETURNING expires_at",
    )
    .bind(&target.person_id)
    .bind(auth::hash(&secret))
    .bind(&permissions)
    .bind(&manager.person_id)
    .bind(LINK_DAYS)
    .fetch_one(&mut *transaction)
    .await?;
    sqlx::query("DELETE FROM invitation_workspaces WHERE person_id = $1")
        .bind(&target.person_id)
        .execute(&mut *transaction)
        .await?;
    for workspace in &invited_to {
        sqlx::query(
            "INSERT INTO invitation_workspaces (person_id, organisation_id, workspace_id)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(&target.person_id)
        .bind(&actor.organisation_id)
        .bind(&workspace.id)
        .execute(&mut *transaction)
        .await?;
    }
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

#[derive(Serialize, sqlx::FromRow)]
struct WithoutGitHub {
    key: String,
}

/// Who has an account but cannot sign in until they accept an invitation.
async fn without_github(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.require("people:read")?;
    let items: Vec<WithoutGitHub> = sqlx::query_as(
        "SELECT p.key FROM people p
         JOIN local_accounts a ON a.person_id = p.id
         WHERE p.organisation_id = $1
           AND NOT EXISTS (SELECT 1 FROM github_accounts g WHERE g.person_id = p.id)
         ORDER BY p.key",
    )
    .bind(&actor.organisation_id)
    .fetch_all(&pool)
    .await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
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
    organisation: String,
    key: String,
    name: String,
    expires_at: DateTime<Utc>,
}

async fn find_link(pool: &PgPool, hash: &[u8]) -> Result<Option<Link>, sqlx::Error> {
    sqlx::query_as(
        "SELECT o.name AS organisation, p.key, p.name, l.expires_at
         FROM sign_in_links l
         JOIN people p ON p.id = l.person_id
         JOIN organisations o ON o.id = p.organisation_id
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
    Extension(terms): Extension<Arc<Option<Terms>>>,
    headers: HeaderMap,
    Body(Secret { secret }): Body<Secret>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let Some(link) = find_link(&pool, &auth::hash(&secret)).await? else {
        return not_valid(&sign_in);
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
