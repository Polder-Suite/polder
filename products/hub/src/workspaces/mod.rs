//! The workspaces of an organisation and who is in them. Only Hub makes and changes
//! them, and the products copy them. Listing them is the same as in every product.
//!
//! Organisation admins do everything. A workspace admin renames it, manages its members
//! and makes it private or open. `manage` decides that, and not the access that products
//! use, because being a member is not enough to change a workspace itself.

mod domain;
mod http;
mod manage;
mod store;

use axum::{
    Router,
    routing::{get, post, put},
};
use sqlx::PgPool;

pub(crate) use store::{add_admin_of_all, add_member_of};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/workspaces/{key}", put(http::save))
        .route("/workspaces/{key}/archive", post(http::archive))
        .route("/workspaces/{key}/restore", post(http::restore))
        .route("/workspaces/{key}/members", get(http::members))
        .route(
            "/workspaces/{key}/members/{person}",
            put(http::set_member).delete(http::remove_member),
        )
}
