//! Projects and their statuses. `domain` has the rules for which statuses there can be.

mod domain;
mod http;
mod store;

use axum::{Router, routing::get};
use polder_core::error::ApiError;
use sqlx::PgPool;

pub(crate) use domain::{Group, ProjectKey, StatusId, StatusName};
pub(crate) use store::{find, find_status, first_todo, next_number, open, read};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/projects", get(http::list))
        .route("/projects/{key}", get(http::get).put(http::put))
}

pub(crate) fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no project {key}"),
        "Find it with GET /v1/projects, or create it with PUT /v1/projects/{key}",
    )
}
