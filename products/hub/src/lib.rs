//! Polder Hub: where people sign in to every product.
//!
//! It knows who people are and whether they may sign in, and nothing about what they
//! may do in a product. They sign in with GitHub or with an OpenID Connect
//! provider, and only Hub has invitations.

mod blocking;
mod deletion;
mod invitations;
mod limits;
mod oauth;
mod organisations;
mod products;
mod provider;
mod roles;
mod terms;
mod tokens;
mod workspaces;

use std::sync::Arc;

use axum::{Extension, Router};
use polder_core::{
    server::{self, Product},
    sign_in::SignIn,
};
use rust_embed::RustEmbed;
use sqlx::PgPool;

pub use terms::Terms;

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
    permissions: polder_core::suite::permissions::HUB,
    migrations: || sqlx::migrate!(),
    erasure: deletion::ERASURE,
    limits: limits::LIMITS,
    router,
    web: Web::get,
};

pub fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    let terms = Terms::from_lookup(|name| std::env::var(name).ok());
    router_with(pool, sign_in, terms)
}

/// [`router`], with these terms to accept instead of those of the environment.
pub fn router_with(pool: PgPool, sign_in: Arc<SignIn>, terms: Option<Terms>) -> Router {
    let api = Router::new()
        .merge(products::routes())
        .merge(oauth::routes())
        .merge(blocking::routes())
        .merge(deletion::routes())
        .merge(organisations::routes())
        .merge(workspaces::routes())
        .merge(tokens::routes())
        .merge(roles::routes())
        .merge(invitations::routes());
    let public = Router::new()
        .merge(products::public_routes())
        .merge(oauth::public_routes())
        .merge(tokens::public_routes())
        .merge(invitations::public_routes())
        .merge(provider::public_routes())
        .layer(Extension(Arc::new(terms)));
    server::base(pool, sign_in, api, public, oauth::outside_routes())
}
