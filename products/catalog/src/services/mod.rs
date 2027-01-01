//! `/v1/services`: the items of kind `service`, with the requests and answers they had
//! before there were other items. The logic is in [`crate::items`],
//! [`crate::relations`] and [`crate::sources`].

mod http;
pub mod tools;

use axum::{
    Router,
    routing::{get, put},
};
use sqlx::PgPool;

pub use http::unknown;

pub fn routes() -> Router<PgPool> {
    Router::new()
        .route("/services", get(http::list))
        .route("/services/{key}", get(http::get).put(http::put))
        .route("/services/{key}/impact", get(http::get_impact))
        .route("/services/{key}/dependencies", put(http::put_dependencies))
        .route("/sources/{name}/services", put(http::sync))
}
