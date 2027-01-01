//! Incidents. The pager does not know about them: nothing here writes to or
//! locks a table of alerts, and declaring one does not stop any paging.
//!
//! `postmortem` writes the draft of a postmortem. It is pure: no database and no clock.

mod domain;
mod http;
mod postmortem;
mod store;
mod tools;

use axum::{
    Router,
    routing::{get, post, put},
};
use sqlx::PgPool;

pub(crate) use http::{Filter, find, one, timeline};
pub(crate) use tools::{
    add_follow_up, declare, mark_detail, mark_entry, mark_incident, post_update, tools,
};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/incidents", get(http::list).post(http::post))
        .route("/incidents/{key}", get(http::get))
        .route("/incidents/{key}/updates", post(http::post_update))
        .route("/incidents/{key}/timeline", get(http::get_timeline))
        .route("/incidents/{key}/roles/{role}", put(http::put_role))
        .route("/incidents/{key}/follow-ups", post(http::post_follow_up))
        .route(
            "/incidents/{key}/follow-ups/{id}/done",
            post(http::finish_follow_up),
        )
        .route(
            "/incidents/{key}/follow-ups/{id}/reopen",
            post(http::reopen_follow_up),
        )
        .route("/incidents/{key}/resolve", post(http::resolve))
        .route("/incidents/{key}/postmortem", get(http::get_postmortem))
}
