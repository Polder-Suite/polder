//! Signing in with Polder Hub, over OpenID Connect.
//!
//! Hub decides who someone is. What they may do stays in this product. Without Hub
//! everything here does nothing, and people sign in with a password.

mod flow;
mod openid;
mod outgoing;
mod settings;

use axum::{Router, http::Method};
use serde_json::{Value, json};
use sqlx::{PgExecutor, PgPool};

use self::outgoing::Caller;
use crate::error::ApiError;

const NAME: &str = "Polder Hub";

/// Need a session or a token.
pub(crate) fn routes() -> Router<PgPool> {
    settings::routes().merge(flow::routes())
}

/// For someone who is not signed in yet.
pub(crate) fn public_routes() -> Router<PgPool> {
    flow::public_routes()
}

#[derive(Clone, sqlx::FromRow)]
pub(crate) struct Connection {
    pub address: String,
    client_id: String,
    client_secret: String,
    everyone_permissions: Option<Vec<String>>,
    /// Someone signed in with it, so only administrators still use a password.
    pub is_confirmed: bool,
}

impl Connection {
    pub(crate) async fn find(database: impl PgExecutor<'_>) -> Result<Option<Self>, sqlx::Error> {
        sqlx::query_as(
            "SELECT address, client_id, client_secret, everyone_permissions,
                confirmed_at IS NOT NULL AS is_confirmed
             FROM hub_connection",
        )
        .fetch_optional(database)
        .await
    }

    async fn require(database: impl PgExecutor<'_>) -> Result<Self, ApiError> {
        Self::find(database).await?.ok_or_else(|| {
            ApiError::conflict(
                "no_hub",
                "This product is not connected to Polder Hub",
                "Sign in with your key and password",
            )
        })
    }

    /// Safe to show to everybody, also before they sign in.
    pub(crate) fn shown(&self) -> Value {
        json!({ "name": NAME, "address": self.address })
    }

    /// Tells Hub that this product stopped using it. When that fails, an administrator
    /// can remove the product there.
    async fn say_goodbye(&self) {
        let secret = Some(self.client_secret.as_str());
        let result = async {
            let caller = Caller::new(&self.address)?;
            caller
                .call::<Value>(Method::DELETE, "/v1/connect", secret, &json!({}))
                .await
        };
        if let Err(error) = result.await {
            tracing::warn!(%error, "Could not tell Polder Hub that it is disconnected");
        }
    }
}
