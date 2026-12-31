//! The workspaces of one GitHub account. It is another person in each of them, and a
//! session is for one of those.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    response::Response,
    routing::{get, put},
};
use polder_core::{
    accounts::{self, Permissions},
    audit,
    auth::Actor,
    error::ApiError,
    http::Body,
    sign_in::{self, Account, SignIn},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/session/workspaces", get(list))
        .route("/session/workspace", put(switch))
}

fn no_access() -> ApiError {
    ApiError::forbidden(
        "no_access",
        "You have no access to this Hub",
        "Ask someone who manages accounts here to give you access",
    )
}

/// Take this before the lock on a workspace, so that sign-ins do not wait for each other
/// in a circle.
pub(crate) async fn lock_accounts(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("LOCK TABLE github_accounts IN SHARE ROW EXCLUSIVE MODE")
        .execute(connection)
        .await?;
    Ok(())
}

/// The person of this GitHub account who signed in last and still may, or nothing when the
/// account is new here. An account that may not sign in anywhere is refused.
pub(crate) async fn last_used(
    connection: &mut PgConnection,
    github_id: i64,
) -> Result<Option<String>, ApiError> {
    let found: Option<Option<String>> = sqlx::query_scalar(
        "SELECT a.person_id FROM github_accounts g
         LEFT JOIN local_accounts a ON a.person_id = g.person_id
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = a.person_id)
         WHERE g.github_id = $1
         ORDER BY a.person_id IS NULL, g.used_at DESC LIMIT 1",
    )
    .bind(github_id)
    .fetch_optional(connection)
    .await?;
    match found {
        Some(None) => Err(no_access()),
        found => Ok(found.flatten()),
    }
}

/// A new session for this person, who has a GitHub account. The caller holds
/// [`lock_accounts`].
pub(crate) async fn enter(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    person_id: &str,
) -> Result<(Actor, String), ApiError> {
    let (workspace_id, key): (String, String) =
        sqlx::query_as("SELECT workspace_id, key FROM people WHERE id = $1")
            .bind(person_id)
            .fetch_one(&mut *connection)
            .await?;
    // So that nobody blocks them in the meantime.
    accounts::lock(connection, &workspace_id).await?;
    let permissions: Option<Permissions> = sqlx::query_scalar(
        "SELECT permissions FROM local_accounts a WHERE person_id = $1
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = a.person_id)",
    )
    .bind(person_id)
    .fetch_optional(&mut *connection)
    .await?;
    let account = Account {
        person_id: person_id.to_owned(),
        workspace_id,
        permissions: permissions.ok_or_else(no_access)?,
    };
    sqlx::query("UPDATE github_accounts SET used_at = now() WHERE person_id = $1")
        .bind(person_id)
        .execute(&mut *connection)
        .await?;
    Ok(sign_in::start_session(connection, sign_in, account, &key).await?)
}

#[derive(Serialize, sqlx::FromRow)]
struct Workspace {
    name: String,
    /// The one of this session.
    current: bool,
    #[serde(skip)]
    person_id: String,
}

/// Where the person of this session can sign in with the same GitHub account.
async fn find_workspaces(
    connection: &mut PgConnection,
    actor: &Actor,
) -> Result<Vec<Workspace>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT w.name, w.id = me.workspace_id AS current, p.id AS person_id
         FROM people me
         JOIN github_accounts mine ON mine.person_id = me.id
         JOIN github_accounts g ON g.github_id = mine.github_id
         JOIN people p ON p.id = g.person_id
         JOIN local_accounts a ON a.person_id = p.id
         JOIN workspaces w ON w.id = p.workspace_id
         WHERE me.workspace_id = $1 AND me.key = $2
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = p.id)
         ORDER BY w.name",
    )
    .bind(&actor.workspace_id)
    .bind(actor.person()?)
    .fetch_all(connection)
    .await?)
}

async fn list(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.require_session("Only a person who is signed in has workspaces to switch between")?;
    let mut connection = pool.acquire().await?;
    let items = find_workspaces(&mut connection, &actor).await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch {
    workspace: String,
}

/// Ends this session and starts one in another workspace.
async fn switch(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(asked): Body<Switch>,
) -> Result<Response, ApiError> {
    actor.require_session("Only a person who is signed in can switch workspaces")?;
    let mut transaction = pool.begin().await?;
    lock_accounts(&mut transaction).await?;
    let found = find_workspaces(&mut transaction, &actor).await?;
    let found = found
        .into_iter()
        .find(|workspace| workspace.name == asked.workspace)
        .ok_or_else(|| {
            ApiError::not_found(
                "You are not in a workspace with this name",
                "Look up yours with GET /v1/session/workspaces",
            )
        })?;
    let (new_actor, secret) = enter(&mut transaction, &sign_in, &found.person_id).await?;
    sqlx::query("UPDATE tokens SET revoked_at = now() WHERE id = $1")
        .bind(&actor.token_id)
        .execute(&mut *transaction)
        .await?;
    let key = actor.person()?;
    audit::record(&mut transaction, &actor, "session.ended", key, json!({})).await?;
    transaction.commit().await?;
    sign_in::signed_in(&pool, &sign_in, StatusCode::OK, &new_actor, &secret).await
}
