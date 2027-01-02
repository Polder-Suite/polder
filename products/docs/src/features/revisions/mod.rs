//! What a page was after every change, and going back to it. Revisions are only added,
//! and never changed.

pub(crate) mod get_revision;
pub(crate) mod list_revisions;
pub(crate) mod restore_revision;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/pages/{id}/revisions", get(list_revisions::handle))
        .route(
            "/pages/{id}/revisions/{revision}",
            get(get_revision::handle),
        )
        .route(
            "/pages/{id}/revisions/{revision}/restore",
            post(restore_revision::handle),
        )
}
