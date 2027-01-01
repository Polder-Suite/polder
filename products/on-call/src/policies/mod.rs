//! Escalation policies: who is paged for a service, and who next when nobody answers.
//!
//! `escalation` says which steps are due. It is pure: no database and no clock.

mod domain;
mod escalation;
mod http;
mod store;

use axum::{Router, routing::get};
use sqlx::PgPool;

pub(crate) use domain::schedules_in;
pub(crate) use escalation::{Method, Outcome, Position, Step, Target, advance, run_next_now};
pub(crate) use store::{route, using_schedule};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/escalation-policies", get(http::list))
        .route("/escalation-policies/{id}", get(http::get).put(http::put))
}
