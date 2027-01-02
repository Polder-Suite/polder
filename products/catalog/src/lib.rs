//! Polder Catalog.

mod changes;
mod erasure;
mod items;
mod limits;
mod page;
mod relations;
mod services;
mod sources;
mod teams;
mod tools;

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
    limits: limits::LIMITS,
    router,
    web: Web::get,
};

fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    let api = Router::new()
        .merge(items::routes())
        .merge(relations::routes())
        .merge(services::routes())
        .merge(sources::routes())
        .merge(changes::routes())
        .merge(teams::routes());
    server::router(pool.clone(), sign_in, api, tools::Tools { pool })
}
