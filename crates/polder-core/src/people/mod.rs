//! The people in an organisation.
//!
//! The example of how a feature is laid out: `domain` holds the rules, `store` the
//! queries and `http` the routes. Other features only use what is exported here.

mod domain;
mod http;
mod store;

use axum::{Router, routing::get};
use sqlx::PgPool;

pub(crate) use store::{add_with_free_key, is_deleted};
pub use store::{check_people, ensure_organisation, ensure_person};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/people", get(http::list))
        .route("/people/{key}", axum::routing::put(http::put))
}
