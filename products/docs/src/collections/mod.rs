//! Collections: what the pages of a workspace are kept in. Who may see and change
//! one follows from its workspace.

mod domain;
mod http;
mod store;
pub(crate) mod tools;

use axum::{
    Router,
    routing::{get, patch},
};
use sqlx::PgPool;

pub(crate) use store::{counterpart, find, only};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/collections", get(http::get_all).post(http::post))
        .route("/collections/{id}", patch(http::patch).delete(http::delete))
}
