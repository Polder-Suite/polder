//! Polder Hub: one sign-in for several products.
//!
//! It knows who people are and whether they may sign in, and nothing about what they
//! may do in a product. People, passwords, invitations and sessions are the shared parts
//! that every product has. Only what is here is special.

mod keys;
mod oauth;
mod products;

use std::sync::Arc;

use axum::{
    Router,
    routing::{delete, get, post, put},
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

/// To sign in to the connected products. An administrator has all permissions, and
/// everybody else only this one.
const USE: &str = "products:use";

pub const PRODUCT: Product = Product {
    name: "Polder Hub",
    command: "polder-hub",
    permissions: &[USE, "people:read", "people:write", "accounts:write"],
    migrations: || sqlx::migrate!(),
    router,
    web: Web::get,
};

pub fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    let api = Router::new()
        .route("/products", get(products::list))
        .route("/products/approve", put(products::approve))
        .route("/products/{id}", delete(products::remove))
        .route("/oauth/authorize", put(oauth::authorize));
    // The servers of the products call these. Each checks the code or the secret itself.
    let public = Router::new()
        .route("/connect", post(products::connect).delete(products::leave))
        .route("/oauth/token", post(oauth::token))
        .route("/oauth/keys", get(oauth::keys));
    let outside = Router::new().route("/.well-known/openid-configuration", get(oauth::discover));
    server::base(pool, sign_in, api, public, outside)
}
