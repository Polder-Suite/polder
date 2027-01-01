//! Items: the tasks, bugs and stories.
//!
//! `actions` is what the API and the MCP tools share. `rank` has the order in a column
//! and `next` what to pick up, both without a database.

mod actions;
mod batch;
mod domain;
mod http;
mod next;
mod rank;
mod store;
pub(crate) mod tools;

use axum::{
    Router,
    routing::{get, post},
};
use polder_core::error::ApiError;
use sqlx::PgPool;

pub(crate) use actions::carry_over;
pub(crate) use domain::ItemKey;
pub(crate) use store::{Item, column, read};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/items", get(http::list).post(http::post))
        .route("/items/batch", post(batch::post))
        .route(
            "/items/{key}",
            get(http::get).patch(http::patch).delete(http::delete),
        )
        .route("/items/{key}/move", post(http::post_move))
}

pub(crate) fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items?q={text}",
    )
}
