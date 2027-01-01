//! Alerts: what is wrong now, who takes it and who is paged when nobody does.
//!
//! [`crate::events`] opens and ends them, and [`crate::worker`] pages.

mod domain;
mod http;
mod store;
mod tools;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) use domain::{Cut, DedupKey, EntryKind, Link, NewAlert, Service, Title};
pub(crate) use http::{Filter, find, one, timeline};
pub(crate) use store::{
    Due, add_entry, add_page, insert, merge, move_on, next_due, open_with_key, resolve,
};
pub(crate) use tools::{acknowledge, acknowledge_tool, mark_outside};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/alerts", get(http::list))
        .route("/alerts/{id}", get(http::get))
        .route("/alerts/{id}/timeline", get(http::get_timeline))
        .route("/alerts/{id}/acknowledge", post(http::post_acknowledge))
        .route("/alerts/{id}/escalate", post(http::escalate))
        .route("/alerts/{id}/resolve", post(http::resolve))
}
