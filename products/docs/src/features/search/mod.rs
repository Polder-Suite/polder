//! Finding passages in pages.

pub(crate) mod search_docs;

use axum::{Router, routing::get};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/search", get(search_docs::handle))
}
