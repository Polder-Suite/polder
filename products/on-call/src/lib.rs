//! Polder On-call.

pub mod api;
pub mod escalation;
pub mod rotation;
pub mod tools;
pub mod worker;

use axum::{
    Router,
    routing::{get, post},
};
use polder_core::server::{self, Product};
use sqlx::PgPool;

use crate::api::{alerts, events, on_call, policies, schedules};

pub const PRODUCT: Product = Product {
    name: "Polder On-call",
    command: "polder-on-call",
    permissions: &[
        "events:write",
        "alerts:read",
        "alerts:write",
        "people:read",
        "people:write",
        "schedules:read",
        "schedules:write",
        "policies:read",
        "policies:write",
    ],
    migrations: || sqlx::migrate!(),
    router,
};

pub fn router(pool: PgPool) -> Router {
    let api = Router::new()
        .route("/events", post(events::receive))
        .route("/on-call", get(on_call::get))
        .route("/alerts", get(alerts::list))
        .route("/alerts/{id}", get(alerts::get))
        .route("/alerts/{id}/timeline", get(alerts::get_timeline))
        .route("/alerts/{id}/acknowledge", post(alerts::post_acknowledge))
        .route("/alerts/{id}/escalate", post(alerts::escalate))
        .route("/alerts/{id}/resolve", post(alerts::resolve))
        .route("/schedules/{id}", get(schedules::get).put(schedules::put))
        .route("/schedules/{id}/overrides", post(schedules::add_override))
        .route(
            "/escalation-policies/{id}",
            get(policies::get).put(policies::put),
        );
    server::router(pool.clone(), api, tools::Tools { pool })
}
