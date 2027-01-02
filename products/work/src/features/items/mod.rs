//! Items: the tasks, bugs and stories.

pub(crate) mod change_item;
pub(crate) mod change_items_in_batch;
pub(crate) mod create_item;
pub(crate) mod delete_item;
pub(crate) mod get_item;
pub(crate) mod list_items;
pub(crate) mod move_item;
pub(crate) mod update_work;
pub(crate) mod what_is_next;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/items", get(list_items::handle).post(create_item::handle))
        .route("/items/batch", post(change_items_in_batch::handle))
        .route(
            "/items/{key}",
            get(get_item::handle)
                .patch(change_item::handle)
                .delete(delete_item::handle),
        )
        .route("/items/{key}/move", post(move_item::handle))
}
