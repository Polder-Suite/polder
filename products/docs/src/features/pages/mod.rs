//! Pages and runbooks, and how they hang together.

pub(crate) mod archive_page;
pub(crate) mod create_page;
pub(crate) mod get_page;
pub(crate) mod get_tree;
pub(crate) mod list_pages;
pub(crate) mod list_runbooks;
pub(crate) mod unarchive_page;
pub(crate) mod update_page;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/tree", get(get_tree::handle))
        .route("/pages", get(list_pages::handle).post(create_page::handle))
        .route(
            "/pages/{id}",
            get(get_page::handle).patch(update_page::handle),
        )
        .route("/pages/{id}/archive", post(archive_page::handle))
        .route("/pages/{id}/unarchive", post(unarchive_page::handle))
        .route("/runbooks", get(list_runbooks::handle))
}
