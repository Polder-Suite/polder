//! Signing in with Polder Hub, over OpenID Connect.
//!
//! Hub decides who someone is. What they may do stays in this product. Sessions, tokens
//! and workers never wait for Hub: only signing in, connecting and giving access do.

mod access;
mod flow;
mod openid;
mod outgoing;

pub use openid::HubClaims;

use std::{collections::HashSet, sync::Arc, time::Duration};

use axum::{Router, http::Method};
use openidconnect::core::CoreJsonWebKeySet;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgExecutor, PgPool, types};

use self::outgoing::{Caller, Failure};
use crate::{audit, config::is_protected, error::ApiError, sign_in::SignIn};

const NAME: &str = "Polder Hub";
const BLOCKED_CHECK_START_SECONDS: u64 = 10;
const BLOCKED_CHECK_EVERY_SECONDS: u64 = 120;

/// Need a session or a token.
pub(crate) fn routes() -> Router<PgPool> {
    access::routes()
}

/// For someone who is not signed in yet.
pub(crate) fn public_routes() -> Router<PgPool> {
    flow::public_routes()
}

pub(crate) async fn is_connected(pool: &PgPool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM hub_connection)")
        .fetch_one(pool)
        .await
}

/// Says in the log what whoever starts the server must know.
pub(crate) async fn prepare(
    pool: &PgPool,
    sign_in: &SignIn,
    own_address: &str,
) -> Result<(), sqlx::Error> {
    let hub = sign_in.hub_url().unwrap_or_default();
    if !is_protected(hub) {
        tracing::warn!(
            "HUB_URL is {hub}, which is not encrypted. Someone on the network between can \
             read and change who signs in. Use https, or only a network that you trust."
        );
    }
    if !is_connected(pool).await? {
        tracing::warn!("Open {own_address} to connect this product to Polder Hub at {hub}");
    }
    Ok(())
}

/// From `HUB_URL`. Every server has one, only a test can leave it out.
fn address(sign_in: &SignIn) -> Result<&str, ApiError> {
    sign_in
        .hub_url()
        .ok_or_else(|| ApiError::internal("HUB_URL is not set"))
}

/// Safe to show to everybody, also before they sign in.
fn shown(sign_in: &SignIn) -> Result<Value, ApiError> {
    Ok(json!({ "name": NAME, "address": address(sign_in)? }))
}

#[derive(Clone, sqlx::FromRow)]
struct Connection {
    hub_id: String,
    keys: types::Json<CoreJsonWebKeySet>,
    client_id: String,
    client_secret: String,
    /// The home workspace here.
    workspace_id: String,
}

/// The workspace here for one in Hub.
#[derive(sqlx::FromRow)]
struct HubWorkspace {
    workspace_id: String,
    /// With these everybody of that workspace gets in.
    everyone_permissions: Option<Vec<String>>,
}

async fn find_workspace(
    database: impl PgExecutor<'_>,
    hub_id: &str,
    hub_workspace_id: &str,
) -> Result<Option<HubWorkspace>, sqlx::Error> {
    sqlx::query_as(
        "SELECT workspace_id, everyone_permissions FROM hub_workspaces
         WHERE hub_id = $1 AND hub_workspace_id = $2",
    )
    .bind(hub_id)
    .bind(hub_workspace_id)
    .fetch_optional(database)
    .await
}

/// Someone in Hub, as Hub tells it to this product.
#[derive(Deserialize, Serialize)]
struct HubPerson {
    subject: String,
    key: String,
    name: String,
    /// Their workspace in Hub. Only used here, so the screens do not get it.
    #[serde(skip_serializing)]
    workspace_id: String,
    #[serde(default)]
    blocked: bool,
}

#[derive(Deserialize)]
struct HubPeople {
    hub_id: String,
    people: Vec<HubPerson>,
}

impl Connection {
    async fn find(database: impl PgExecutor<'_>) -> Result<Option<Self>, sqlx::Error> {
        sqlx::query_as(
            "SELECT hub_id, keys, client_id, client_secret, workspace_id
             FROM hub_connection",
        )
        .fetch_optional(database)
        .await
    }

    async fn require(database: impl PgExecutor<'_>) -> Result<Self, ApiError> {
        Self::find(database).await?.ok_or_else(|| {
            ApiError::conflict(
                "not_connected",
                "This product is not connected to Polder Hub yet",
                "Open this product in a browser and connect it",
            )
        })
    }

    /// Everybody in Hub, of all workspaces, also people without access here.
    async fn people(&self, address: &str) -> Result<Vec<HubPerson>, Failure> {
        // Another Hub must not get the secret of this product.
        openid::discover(address, Some(&self.hub_id)).await?;
        let secret = Some(self.client_secret.as_str());
        let found: HubPeople = Caller::new(address)?
            .call(Method::GET, "/v1/connect/people", secret, &json!({}))
            .await?;
        if found.hub_id == self.hub_id {
            Ok(found.people)
        } else {
            Err(Failure::AnotherHub)
        }
    }
}

#[derive(sqlx::FromRow)]
struct LinkedState {
    person_id: String,
    workspace_id: String,
    key: String,
    subject: String,
    is_blocked: bool,
}

/// Checks Hub for blocked people and revokes their sessions and personal/agent tokens here.
/// Does nothing if Hub is unreachable, returns a different id, or returns an empty list.
pub async fn check_blocked(pool: &PgPool, address: &str) -> Result<usize, String> {
    let Some(hub) = Connection::find(pool).await.map_err(|e| e.to_string())? else {
        return Ok(0);
    };
    let people = hub.people(address).await.map_err(|e| e.to_string())?;
    if people.is_empty() {
        tracing::warn!("Polder Hub returned no people; keeping existing sessions");
        return Ok(0);
    }
    let blocked: HashSet<&str> = people
        .iter()
        .filter(|person| person.blocked)
        .map(|person| person.subject.as_str())
        .collect();
    let known: HashSet<&str> = people
        .iter()
        .map(|person| person.subject.as_str())
        .collect();

    let mut transaction = pool.begin().await.map_err(|e| e.to_string())?;
    let linked: Vec<LinkedState> = sqlx::query_as(
        "SELECT l.person_id, p.workspace_id, p.key, l.subject, l.blocked_at IS NOT NULL AS is_blocked
         FROM linked_people l
         JOIN people p ON p.id = l.person_id
         WHERE l.hub_id = $1",
    )
    .bind(&hub.hub_id)
    .fetch_all(&mut *transaction)
    .await
    .map_err(|e| e.to_string())?;

    let mut newly_blocked = 0usize;
    for person in linked {
        if blocked.contains(person.subject.as_str()) {
            if !person.is_blocked {
                sqlx::query("UPDATE linked_people SET blocked_at = now() WHERE person_id = $1")
                    .bind(&person.person_id)
                    .execute(&mut *transaction)
                    .await
                    .map_err(|e| e.to_string())?;
                // Service tokens have no person_key and stay working.
                let revoked: Vec<bool> = sqlx::query_scalar(
                    "UPDATE tokens SET revoked_at = now()
                     WHERE workspace_id = $1 AND person_key = $2 AND revoked_at IS NULL
                     RETURNING is_session",
                )
                .bind(&person.workspace_id)
                .bind(&person.key)
                .fetch_all(&mut *transaction)
                .await
                .map_err(|e| e.to_string())?;
                let tokens_revoked = revoked.iter().filter(|is_session| !**is_session).count();
                audit::record_server(
                    &mut transaction,
                    &person.workspace_id,
                    "person.blocked_by_hub",
                    &person.key,
                    json!({ "tokens_revoked": tokens_revoked }),
                )
                .await
                .map_err(|e| e.to_string())?;
                newly_blocked += 1;
            }
        } else if known.contains(person.subject.as_str()) && person.is_blocked {
            sqlx::query("UPDATE linked_people SET blocked_at = NULL WHERE person_id = $1")
                .bind(&person.person_id)
                .execute(&mut *transaction)
                .await
                .map_err(|e| e.to_string())?;
            audit::record_server(
                &mut transaction,
                &person.workspace_id,
                "person.unblocked_by_hub",
                &person.key,
                json!({}),
            )
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    transaction.commit().await.map_err(|e| e.to_string())?;
    Ok(newly_blocked)
}

/// Polls Hub in the background so blocked people lose access here without blocking product work.
pub(crate) async fn watch_blocked(pool: PgPool, sign_in: Arc<SignIn>) {
    let Some(address) = sign_in.hub_url().map(str::to_owned) else {
        return;
    };
    tokio::time::sleep(Duration::from_secs(BLOCKED_CHECK_START_SECONDS)).await;
    let mut interval = tokio::time::interval(Duration::from_secs(BLOCKED_CHECK_EVERY_SECONDS));
    loop {
        interval.tick().await;
        if let Err(error) = check_blocked(&pool, &address).await {
            tracing::warn!(%error, "Could not check blocked people in Polder Hub");
        }
    }
}
