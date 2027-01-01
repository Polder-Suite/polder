//! Polder On-call.

pub mod api;
mod erasure;
pub mod escalation;
pub mod incident;
pub mod rotation;
pub mod tools;
pub mod worker;

use std::sync::Arc;

use axum::{
    Router,
    routing::{delete, get, post, put},
};
use polder_core::{
    server::{self, Product},
    sign_in::SignIn,
};
use rust_embed::RustEmbed;
use sqlx::PgPool;

use crate::api::{alerts, events, incidents, on_call, policies, schedules};

/// Read from disk in a debug build, and part of the program in a release build.
#[derive(RustEmbed)]
#[folder = "../../web/on-call/dist"]
#[allow_missing = true]
struct Web;

pub const PRODUCT: Product = Product {
    name: "Polder On-call",
    command: "polder-on-call",
    permissions: &[
        "events:write",
        "alerts:read",
        "alerts:write",
        "people:read",
        "people:write",
        "accounts:write",
        "schedules:read",
        "schedules:write",
        "policies:read",
        "policies:write",
        "incidents:read",
        "incidents:write",
    ],
    migrations: || sqlx::migrate!(),
    erasure: erasure::ERASURE,
    router,
    web: Web::get,
};

/// The background work: escalating. Never returns.
pub async fn work(pool: PgPool) {
    tracing::warn!("Pages are only stored for now: nobody gets a message or a call yet");
    worker::run(pool).await;
}

pub fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    let api = Router::new()
        .route("/events", post(events::receive))
        .route("/on-call", get(on_call::get))
        .route("/alerts", get(alerts::list))
        .route("/alerts/{id}", get(alerts::get))
        .route("/alerts/{id}/timeline", get(alerts::get_timeline))
        .route("/alerts/{id}/acknowledge", post(alerts::post_acknowledge))
        .route("/alerts/{id}/escalate", post(alerts::escalate))
        .route("/alerts/{id}/resolve", post(alerts::resolve))
        .route("/schedules", get(schedules::list))
        .route("/schedules/{id}/shifts", get(schedules::shifts))
        .route("/schedules/{id}", get(schedules::get).put(schedules::put))
        .route("/schedules/{id}/overrides", post(schedules::add_override))
        .route(
            "/schedules/{id}/overrides/{override_id}",
            delete(schedules::remove_override),
        )
        .route("/escalation-policies", get(policies::list))
        .route(
            "/escalation-policies/{id}",
            get(policies::get).put(policies::put),
        )
        .route("/incidents", get(incidents::list).post(incidents::declare))
        .route("/incidents/{key}", get(incidents::get))
        .route("/incidents/{key}/updates", post(incidents::post_update))
        .route("/incidents/{key}/timeline", get(incidents::get_timeline))
        .route("/incidents/{key}/roles/{role}", put(incidents::put_role))
        .route(
            "/incidents/{key}/follow-ups",
            post(incidents::post_follow_up),
        )
        .route(
            "/incidents/{key}/follow-ups/{id}/done",
            post(incidents::finish_follow_up),
        )
        .route(
            "/incidents/{key}/follow-ups/{id}/reopen",
            post(incidents::reopen_follow_up),
        )
        .route("/incidents/{key}/resolve", post(incidents::resolve))
        .route(
            "/incidents/{key}/postmortem",
            get(incidents::get_postmortem),
        );
    server::router(pool.clone(), sign_in, api, tools::Tools { pool })
}
