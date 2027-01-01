//! Signing up and signing in with the sign-in provider of this Hub: GitHub or an OpenID
//! Connect provider.
//!
//! This is the only way into Hub, also for the first account and for an invitation.
//! `github` and `oidc` ask the provider who someone is, and `accounts` decides whether they
//! get in.

mod accounts;
mod domain;
mod github;
mod http;
mod oidc;
mod store;

use axum::{
    Router,
    http::StatusCode,
    routing::{get, post},
};
use polder_core::{config::Provider, error::ApiError, sign_in::SignIn};
use sqlx::PgPool;

/// Signing in needs no token.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/setup", get(http::get_setup))
        .route("/login/start", post(http::start))
        .route("/login/finish", post(http::finish))
        .route("/login/organisation", post(http::make_organisation))
}

/// The server does not start without it.
pub(crate) fn current(sign_in: &SignIn) -> Result<&Provider, ApiError> {
    sign_in
        .provider()
        .ok_or_else(|| ApiError::internal("no sign-in provider is set up"))
}

/// Neither the request nor the answer goes into an error, because they hold the secret
/// and the token. `cause` goes to the log.
fn unavailable(name: &str, cause: &str) -> ApiError {
    tracing::warn!(cause, "Could not use the sign-in provider");
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "provider_unavailable",
        format!("{name} did not give the expected answer"),
        "Try again later. The log of this server says what went wrong.",
    )
}

fn refused(name: &str) -> ApiError {
    ApiError::forbidden(
        "provider_refused",
        format!("{name} did not accept this sign-in"),
        "Start again",
    )
}
