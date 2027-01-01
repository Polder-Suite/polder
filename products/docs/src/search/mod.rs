//! Finding passages, with the full text search that is part of every Postgres.

mod http;
pub(crate) mod passages;
mod store;
pub(crate) mod tools;

use axum::{Router, routing::get};
use sqlx::PgPool;

pub(crate) use store::index;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/search", get(http::get))
}
