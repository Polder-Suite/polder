//! Polder On-call.

mod alerts;
mod erasure;
mod events;
mod incidents;
mod limits;
mod on_call;
mod page;
mod people;
mod policies;
mod schedules;
mod severity;
mod tools;
pub mod worker;

use std::sync::Arc;

use axum::Router;
use polder_core::{
    server::{self, Product},
    sign_in::SignIn,
};
use rust_embed::RustEmbed;
use sqlx::PgPool;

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
    limits: limits::LIMITS,
    router,
    web: Web::get,
};

/// The background work: escalating. Never returns.
pub async fn work(pool: PgPool) {
    tracing::warn!("Pages are only stored for now: nobody gets a message or a call yet");
    worker::run(pool).await;
}

pub fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    let api = events::routes()
        .merge(on_call::routes())
        .merge(alerts::routes())
        .merge(schedules::routes())
        .merge(policies::routes())
        .merge(incidents::routes());
    server::router(pool.clone(), sign_in, api, tools::Tools { pool })
}
