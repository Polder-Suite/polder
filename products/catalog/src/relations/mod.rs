//! How items are related, and what breaks when one of them does.

mod domain;
mod http;
mod store;
pub mod tools;

use axum::{
    Router,
    routing::{get, put},
};
use sqlx::PgPool;

pub use domain::RelationType;
pub use http::{Reach, Target, impact, replace_needs};
pub use store::{declared_needs, incoming, leave_behind, outgoing};

pub fn routes() -> Router<PgPool> {
    Router::new()
        .route("/items/{key}/relations", put(http::put))
        .route("/items/{key}/impact", get(http::get_impact))
}
