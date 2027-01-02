//! Projects and their statuses.

pub(crate) mod get_project;
pub(crate) mod list_projects;
pub(crate) mod save_project;

use axum::{Router, routing::get};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/projects", get(list_projects::handle))
        .route(
            "/projects/{key}",
            get(get_project::handle).put(save_project::handle),
        )
}
