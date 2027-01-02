//! Collections: what the pages of a workspace are kept in. Who may see and change
//! one follows from its workspace.

pub(crate) mod create_collection;
pub(crate) mod delete_collection;
pub(crate) mod list_collections;
pub(crate) mod rename_collection;

use axum::{
    Router,
    routing::{get, patch},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route(
            "/collections",
            get(list_collections::handle).post(create_collection::handle),
        )
        .route(
            "/collections/{id}",
            patch(rename_collection::handle).delete(delete_collection::handle),
        )
}
