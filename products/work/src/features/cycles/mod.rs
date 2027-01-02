//! Cycles: a planned stretch of work in one project.

pub(crate) mod change_cycle;
pub(crate) mod complete_cycle;
pub(crate) mod create_cycle;
pub(crate) mod get_cycle;
pub(crate) mod list_cycles;
pub(crate) mod start_cycle;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route(
            "/projects/{key}/cycles",
            get(list_cycles::handle).post(create_cycle::handle),
        )
        .route(
            "/projects/{key}/cycles/{id}",
            get(get_cycle::handle).patch(change_cycle::handle),
        )
        .route(
            "/projects/{key}/cycles/{id}/start",
            post(start_cycle::handle),
        )
        .route(
            "/projects/{key}/cycles/{id}/complete",
            post(complete_cycle::handle),
        )
}
