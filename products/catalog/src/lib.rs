//! Polder Catalog.

pub mod changes;
pub mod impact;
pub mod services;
pub mod teams;
pub mod tools;

use axum::{
    Router,
    routing::{get, post, put},
};
use polder_core::server::{self, Product};
use sqlx::PgPool;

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
    ],
    migrations: || sqlx::migrate!(),
    router,
};

pub fn router(pool: PgPool) -> Router {
    let api = Router::new()
        .route("/services", get(services::list))
        .route("/services/{key}", get(services::get).put(services::put))
        .route("/services/{key}/impact", get(services::get_impact))
        .route(
            "/services/{key}/dependencies",
            put(services::put_dependencies),
        )
        .route("/services/{key}/changes", post(changes::add))
        .route("/changes", get(changes::list))
        .route("/sources/{name}/services", put(services::sync))
        .route("/teams", get(teams::list))
        .route("/teams/{key}", put(teams::put));
    server::router(pool.clone(), api, tools::Tools { pool })
}
