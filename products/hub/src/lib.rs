//! Polder Hub: where people sign in to every product.
//!
//! It knows who people are and whether they may sign in, and nothing about what they
//! may do in a product. They sign in with GitHub, and only Hub has invitations.

mod blocking;
mod deletion;
mod erasure;
mod github;
mod keys;
mod links;
mod oauth;
mod organisations;
mod products;
mod roles;
mod workspaces;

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
#[folder = "../../web/hub/dist"]
#[allow_missing = true]
struct Web;

/// To sign in to the products. An administrator has all permissions, and
/// everybody else only this one.
const USE: &str = "products:use";

pub const PRODUCT: Product = Product {
    name: "Polder Hub",
    command: "polder-hub",
    permissions: &[USE, "people:read", "people:write", "accounts:write"],
    migrations: || sqlx::migrate!(),
    erasure: erasure::ERASURE,
    router,
    web: Web::get,
};

pub fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    let api = Router::new()
        .route("/products", get(products::list))
        .route("/oauth/authorize", put(oauth::authorize))
        .merge(blocking::routes())
        .merge(deletion::routes())
        .merge(organisations::routes())
        .merge(workspaces::routes())
        .merge(roles::routes())
        .merge(links::routes());
    // The servers of the products call these. Each checks the secret itself.
    let public = Router::new()
        .route("/suite/people", get(products::people))
        .route("/suite/people/{subject}/theme", put(products::set_theme))
        .route("/suite/workspaces", get(products::workspaces))
        .route("/oauth/token", post(oauth::token))
        .route("/oauth/keys", get(oauth::keys))
        .merge(links::public_routes())
        .merge(github::public_routes());
    let outside = Router::new().route("/.well-known/openid-configuration", get(oauth::discover));
    server::base(pool, sign_in, api, public, outside)
}
