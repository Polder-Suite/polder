//! Changes that someone proposes and a person accepts or rejects.

mod domain;
mod http;
mod store;
pub(crate) mod tools;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route(
            "/pages/{id}/suggestions",
            get(http::list_of_page).post(http::post),
        )
        .route("/suggestions", get(http::list))
        .route("/suggestions/{id}", get(http::get))
        .route("/suggestions/{id}/accept", post(http::accept))
        .route("/suggestions/{id}/reject", post(http::reject))
}
