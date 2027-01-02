//! The products of this installation, from their addresses in the configuration, and what
//! their servers may ask.

mod http;
mod store;

use axum::{
    Router,
    routing::{get, put},
};
use polder_core::{sign_in::SignIn, suite::InstalledProduct};
use serde::Serialize;
use sqlx::PgPool;

pub(crate) use http::refused;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/products", get(http::list))
}

/// The servers of the products call these. Each checks the secret itself.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/suite/people", get(http::people))
        .route("/suite/people/{subject}/theme", put(http::set_theme))
        .route("/suite/workspaces", get(http::workspaces))
}

#[derive(Serialize)]
pub(crate) struct Configured<'a> {
    /// Also the client id.
    pub id: &'a str,
    pub name: &'a str,
    /// People are only ever sent back to this address.
    pub address: &'a str,
}

/// Those with an address. Hub has none for itself.
fn configured(products: &[InstalledProduct]) -> impl Iterator<Item = Configured<'_>> {
    products.iter().filter_map(|product| {
        Some(Configured {
            id: product.key(),
            name: product.name(),
            address: product.url()?,
        })
    })
}

pub(crate) fn find<'a>(sign_in: &'a SignIn, client_id: &str) -> Option<Configured<'a>> {
    configured(sign_in.products()).find(|product| product.id == client_id)
}
