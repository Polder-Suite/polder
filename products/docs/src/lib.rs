//! Polder Docs.

mod collections;
mod erasure;
mod limits;
mod pages;
mod revisions;
mod search;
mod settings;
mod shared;
mod suggestions;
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
#[folder = "../../web/docs/dist"]
#[allow_missing = true]
struct Web;

pub const PRODUCT: Product = Product {
    name: "Polder Docs",
    command: "polder-docs",
    permissions: &[
        "pages:read",
        "pages:write",
        "spaces:read",
        "spaces:write",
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

pub fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    let api = Router::new()
        .merge(settings::routes())
        .merge(collections::routes())
        .merge(pages::routes())
        .merge(revisions::routes())
        .merge(suggestions::routes())
        .merge(search::routes());
    server::router(pool.clone(), sign_in, api, tools::Tools { pool })
}
