//! Receiving events. Losing an alert is the one failure this must not have, so
//! it repairs small mistakes in an event instead of refusing it.

mod domain;
mod http;
mod store;

use axum::{Router, routing::post};
use sqlx::PgPool;

pub(crate) use store::forget_old;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/events", post(http::receive))
}
