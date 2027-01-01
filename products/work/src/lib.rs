//! Polder Work.

pub mod api;
mod erasure;
pub mod next;
pub mod rank;
pub mod status;
pub mod tools;

use std::sync::Arc;

use axum::{
    Router,
    routing::{get, post},
};
use polder_core::{
    server::{self, Product},
    sign_in::SignIn,
};
use rust_embed::RustEmbed;
use sqlx::PgPool;

use crate::api::{comments, cycles, items, projects};

/// Read from disk in a debug build, and part of the program in a release build.
#[derive(RustEmbed)]
#[folder = "../../web/work/dist"]
#[allow_missing = true]
struct Web;

pub const PRODUCT: Product = Product {
    name: "Polder Work",
    command: "polder-work",
    permissions: &[
        "items:read",
        "items:write",
        "projects:read",
        "projects:write",
        "people:read",
        "people:write",
        "accounts:write",
    ],
    migrations: || sqlx::migrate!(),
    erasure: erasure::ERASURE,
    router,
    web: Web::get,
};

pub fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    let api = Router::new()
        .route("/items", get(items::list).post(items::post))
        .route("/items/batch", post(items::batch))
        .route(
            "/items/{key}",
            get(items::get).patch(items::patch).delete(items::delete),
        )
        .route("/items/{key}/move", post(items::post_move))
        .route(
            "/items/{key}/comments",
            get(comments::list).post(comments::post),
        )
        .route("/items/{key}/history", get(comments::history))
        .route("/projects", get(projects::list))
        .route("/projects/{key}", get(projects::get).put(projects::put))
        .route("/projects/{key}/board", get(projects::board))
        .route(
            "/projects/{key}/cycles",
            get(cycles::list).post(cycles::post),
        )
        .route(
            "/projects/{key}/cycles/{id}",
            get(cycles::get).patch(cycles::patch),
        )
        .route("/projects/{key}/cycles/{id}/start", post(cycles::start))
        .route(
            "/projects/{key}/cycles/{id}/complete",
            post(cycles::complete),
        );
    server::router(pool.clone(), sign_in, api, tools::Tools { pool })
}
