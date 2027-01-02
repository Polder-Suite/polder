//! What people and agents say about an item.

pub(crate) mod add_comment;
pub(crate) mod list_comments;

use axum::{Router, routing::get};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route(
        "/items/{key}/comments",
        get(list_comments::handle).post(add_comment::handle),
    )
}
