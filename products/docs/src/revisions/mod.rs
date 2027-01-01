//! What a page was after every change, and going back to it.

mod domain;
mod http;
mod store;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) use domain::Action;
pub(crate) use store::{read, remember};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/pages/{id}/revisions", get(http::list))
        .route("/pages/{id}/revisions/{revision}", get(http::get))
        .route(
            "/pages/{id}/revisions/{revision}/restore",
            post(http::restore),
        )
}
