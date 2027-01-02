//! API tokens: who has which, making, renaming, regenerating and revoking them. One token can work on several
//! products. The products copy those that are for them.
//!
//! Someone who is signed in manages the tokens that act as themselves. Nobody makes
//! one for another person, because whoever has it can act as that person.
//!
//! A token of a service is of one workspace in the products. Organisation admins manage
//! all of them, and an admin of a workspace those of theirs.

mod http;
mod store;

use axum::{
    Router,
    routing::{get, patch, put},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/tokens", get(http::list).put(http::make))
        .route("/tokens/{id}", patch(http::rename).delete(http::revoke))
        .route("/tokens/{id}/secret", put(http::regenerate))
}

/// The servers of the products call these. Each checks the secret itself.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/suite/tokens/{product}", get(http::for_product))
        .route("/suite/tokens/{product}/used", put(http::used))
}
