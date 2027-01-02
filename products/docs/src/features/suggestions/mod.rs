//! Changes that someone proposes and a person accepts or rejects.

pub(crate) mod accept_suggestion;
pub(crate) mod create_suggestion;
pub(crate) mod get_suggestion;
pub(crate) mod list_page_suggestions;
pub(crate) mod list_suggestions;
pub(crate) mod reject_suggestion;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route(
            "/pages/{id}/suggestions",
            get(list_page_suggestions::handle).post(create_suggestion::handle),
        )
        .route("/suggestions", get(list_suggestions::handle))
        .route("/suggestions/{id}", get(get_suggestion::handle))
        .route("/suggestions/{id}/accept", post(accept_suggestion::handle))
        .route("/suggestions/{id}/reject", post(reject_suggestion::handle))
}
