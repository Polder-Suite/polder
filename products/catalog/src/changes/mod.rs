//! What changed to items, such as a release.

mod domain;
mod http;
mod store;
pub mod tools;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub fn routes() -> Router<PgPool> {
    Router::new()
        .route("/changes", get(http::list))
        .route("/services/{key}/changes", post(http::add))
        .route("/items/{key}/changes", post(http::add_to_item))
}
