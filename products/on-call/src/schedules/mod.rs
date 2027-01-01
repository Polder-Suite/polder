//! Schedules: who takes turns, and who takes over for a while.
//!
//! `rotation` says who is on call at a moment. It is pure: no database and no clock.

mod domain;
mod http;
mod rotation;
mod store;

use axum::{
    Router,
    routing::{delete, get, post},
};
use sqlx::PgPool;

pub(crate) use domain::check_year;
pub(crate) use rotation::on_call;
pub(crate) use store::{in_workspace, load, lock_rota};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/schedules", get(http::list))
        .route("/schedules/{id}/shifts", get(http::shifts))
        .route("/schedules/{id}", get(http::get).put(http::put))
        .route("/schedules/{id}/overrides", post(http::add_override))
        .route(
            "/schedules/{id}/overrides/{override_id}",
            delete(http::remove_override),
        )
}
