//! Polder Work.

mod board;
mod comments;
mod cycles;
mod erasure;
mod history;
mod items;
mod limits;
mod projects;
mod shared;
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
    limits: limits::LIMITS,
    router,
    web: Web::get,
};

fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    let api = Router::new()
        .merge(items::routes())
        .merge(comments::routes())
        .merge(history::routes())
        .merge(projects::routes())
        .merge(board::routes())
        .merge(cycles::routes());
    server::router(pool.clone(), sign_in, api, tools::Tools { pool })
}
