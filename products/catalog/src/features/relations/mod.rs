//! How items are related, and what breaks when one of them does.

pub(crate) mod get_impact;
pub(crate) mod put_relations;

use axum::{
    Router,
    routing::{get, put},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/items/{key}/relations", put(put_relations::handle))
        .route("/items/{key}/impact", get(get_impact::handle))
}
