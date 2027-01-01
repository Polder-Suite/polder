//! The role of a person in an organisation: admin or member. Hub keeps it in their
//! account. An admin is who may manage accounts, and there is always one.

mod domain;
mod http;
mod store;

use axum::{
    Router,
    routing::{get, put},
};
use sqlx::PgPool;

pub(crate) use domain::Role;
pub(crate) use store::check_admin_stays;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/people/roles", get(http::list))
        .route("/people/{key}/role", put(http::set))
}
