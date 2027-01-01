//! Signing in to a product, as an OpenID Connect provider. Only the code flow with PKCE.

mod domain;
mod http;
mod keys;
mod store;

use axum::{
    Router,
    routing::{get, post, put},
};
use sqlx::PgPool;

pub(crate) use store::end_codes;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/oauth/authorize", put(http::authorize))
}

/// The servers of the products call these. Each checks what it needs itself.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/oauth/token", post(http::token))
        .route("/oauth/keys", get(http::keys))
}

/// Where the standard says it is, and not below `/v1`.
pub(crate) fn outside_routes() -> Router<PgPool> {
    Router::new().route("/.well-known/openid-configuration", get(http::discover))
}
