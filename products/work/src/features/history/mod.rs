//! What happened to an item. Nothing in it is ever changed or removed.

pub(crate) mod list_history;

use axum::{Router, routing::get};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/items/{key}/history", get(list_history::handle))
}
