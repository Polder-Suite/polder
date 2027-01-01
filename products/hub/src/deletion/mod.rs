//! Deleting your own account.
//!
//! One account at the sign-in provider is a person in every organisation that it is in, and all of those
//! go. An organisation with nobody else who has an account goes as a whole. In the others
//! the person stays as "Deleted person", and the work of the team stays.
//!
//! The products hear about it when they next ask Hub, see `polder_core::hub`.

mod domain;
mod erasure;
mod http;
mod store;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) use erasure::ERASURE;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/account/deletion", get(http::preview))
        // A `POST`, because it says what it agrees to in its body.
        .route("/account/delete", post(http::delete))
}
