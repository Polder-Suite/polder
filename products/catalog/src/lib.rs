//! Polder Catalog.

mod domain;
mod erasure;
mod features;
mod limits;
mod shared;
mod tools;

use std::sync::Arc;

use axum::Router;
use features::{changes, items, relations, services, sources, teams};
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
    permissions: polder_core::suite::permissions::CATALOG,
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
