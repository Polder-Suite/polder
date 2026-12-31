//! Signing in with Polder Hub, over OpenID Connect.
//!
//! Hub decides who someone is. What they may do stays in this product. Sessions, tokens
//! and workers never wait for Hub: only signing in, connecting and giving access do.

mod access;
mod flow;
mod openid;
mod outgoing;

use axum::{Router, http::Method};
use openidconnect::core::CoreJsonWebKeySet;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgExecutor, PgPool, types};

use self::outgoing::{Caller, Failure};
use crate::{config::is_protected, error::ApiError, sign_in::SignIn};

const NAME: &str = "Polder Hub";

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
    workspace_id: String,
    everyone_permissions: Option<Vec<String>>,
}

/// Someone in Hub, as Hub tells it to this product.
#[derive(Deserialize, Serialize)]
struct HubPerson {
    subject: String,
    key: String,
    name: String,
}

#[derive(Deserialize)]
struct HubPeople {
    hub_id: String,
    people: Vec<HubPerson>,
}

impl Connection {
    async fn find(database: impl PgExecutor<'_>) -> Result<Option<Self>, sqlx::Error> {
        sqlx::query_as(
            "SELECT hub_id, keys, client_id, client_secret, workspace_id, everyone_permissions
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

    /// Everybody in Hub, also people without access here.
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
