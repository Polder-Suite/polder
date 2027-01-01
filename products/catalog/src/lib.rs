//! Polder Catalog.

pub mod changes;
mod erasure;
pub mod impact;
pub mod items;
pub mod services;
pub mod teams;
pub mod tools;

use std::sync::Arc;

use axum::{
    Router,
    routing::{get, post, put},
};
use polder_core::{
    server::{self, Product},
    sign_in::SignIn,
};
use rust_embed::RustEmbed;
use sqlx::PgPool;

/// Read from disk in a debug build, and part of the program in a release build.
#[derive(RustEmbed)]
#[folder = "../../web/catalog/dist"]
#[allow_missing = true]
struct Web;

pub const PRODUCT: Product = Product {
    name: "Polder Catalog",
    command: "polder-catalog",
    permissions: &[
        "services:read",
        "services:write",
        "sources:write",
        "changes:write",
        "teams:read",
        "teams:write",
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
        .route("/services", get(services::list))
        .route("/services/{key}", get(services::get).put(services::put))
        .route("/services/{key}/impact", get(services::get_impact))
        .route(
            "/services/{key}/dependencies",
            put(services::put_dependencies),
        )
        .route("/services/{key}/changes", post(changes::add))
        .route("/items", get(items::list))
        .route(
            "/items/{key}",
            get(items::get).put(items::put).delete(items::delete),
        )
        .route("/items/{key}/relations", put(items::put_relations))
        .route("/items/{key}/impact", get(items::get_impact))
        .route("/items/{key}/changes", post(changes::add_to_item))
        .route("/sources/{name}/items", put(items::put_source))
        .route("/changes", get(changes::list))
        .route("/sources/{name}/services", put(services::sync))
        .route("/teams", get(teams::list))
        .route("/teams/{key}", put(teams::put));
    server::router(pool.clone(), sign_in, api, tools::Tools { pool })
}
