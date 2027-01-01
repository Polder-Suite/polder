//! Signing up and signing in with GitHub, over OAuth with PKCE. No scopes: Hub only asks
//! who someone is. The token of GitHub is used for that one question and then forgotten.
//!
//! This is the only way into Hub, also for the first account and for an invitation.
//! `client` asks GitHub who someone is, and `accounts` decides whether they get in.

mod accounts;
mod client;
mod domain;
mod http;
mod store;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

/// Signing in needs no token.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/setup", get(http::get_setup))
        .route("/github/start", post(http::start))
        .route("/github/finish", post(http::finish))
        .route("/github/organisation", post(http::make_organisation))
}
