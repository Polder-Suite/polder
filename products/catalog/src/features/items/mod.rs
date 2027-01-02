//! Items: services and every other thing.

pub(crate) mod delete_item;
pub(crate) mod get_item;
pub(crate) mod list_items;
pub(crate) mod save_item;

use axum::{Router, routing::get};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/items", get(list_items::handle))
        .route(
            "/items/{key}",
            get(get_item::handle)
                .put(save_item::handle)
                .delete(delete_item::handle),
        )
}
