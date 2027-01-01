//! Polder Docs.

pub mod api;
pub mod edits;
mod emoji;
mod erasure;
pub mod passages;
pub mod tools;
pub mod tree;

use std::sync::Arc;

use axum::{
    Router,
    routing::{get, patch, post},
};
use polder_core::{
    server::{self, Product},
    sign_in::SignIn,
};
use rust_embed::RustEmbed;
use sqlx::PgPool;

use crate::api::{collections, pages, revisions, search, suggestions, workspaces};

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
    router,
    web: Web::get,
};

pub fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    let api = Router::new()
        .route("/tree", get(workspaces::tree))
        .route(
            "/workspaces/{key}/settings",
            get(workspaces::get_settings).put(workspaces::put_settings),
        )
        .route(
            "/collections",
            get(collections::get_all).post(collections::post),
        )
        .route(
            "/collections/{id}",
            patch(collections::patch).delete(collections::delete),
        )
        .route("/pages", get(pages::list).post(pages::post))
        .route("/pages/{id}", get(pages::get).patch(pages::patch))
        .route("/pages/{id}/archive", post(pages::archive))
        .route("/pages/{id}/unarchive", post(pages::unarchive))
        .route("/pages/{id}/revisions", get(revisions::list))
        .route("/pages/{id}/revisions/{revision}", get(revisions::get))
        .route(
            "/pages/{id}/revisions/{revision}/restore",
            post(revisions::restore),
        )
        .route(
            "/pages/{id}/suggestions",
            get(suggestions::list_of_page).post(suggestions::post),
        )
        .route("/suggestions", get(suggestions::list))
        .route("/suggestions/{id}", get(suggestions::get))
        .route("/suggestions/{id}/accept", post(suggestions::accept))
        .route("/suggestions/{id}/reject", post(suggestions::reject))
        .route("/search", get(search::get))
        .route("/runbooks", get(pages::runbooks));
    server::router(pool.clone(), sign_in, api, tools::Tools { pool })
}
