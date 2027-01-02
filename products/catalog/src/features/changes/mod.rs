//! What changed to items, such as a release.

pub(crate) mod add_item_change;
pub(crate) mod add_service_change;
pub(crate) mod list_changes;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/changes", get(list_changes::handle))
        .route("/services/{key}/changes", post(add_service_change::handle))
        .route("/items/{key}/changes", post(add_item_change::handle))
}
