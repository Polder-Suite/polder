//! The board: the items of a project in columns, one for each status.

pub(crate) mod get_board;

use axum::{Router, routing::get};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/projects/{key}/board", get(get_board::handle))
}
