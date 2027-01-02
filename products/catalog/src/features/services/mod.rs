//! `/v1/services`: the items of kind `service`, with the requests and answers they had
//! before there were other items.

pub(crate) mod get_service;
pub(crate) mod get_service_impact;
pub(crate) mod list_services;
pub(crate) mod put_dependencies;
pub(crate) mod save_service;
pub(crate) mod sync_services;

use axum::{
    Router,
    routing::{get, put},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/services", get(list_services::handle))
        .route(
            "/services/{key}",
            get(get_service::handle).put(save_service::handle),
        )
        .route("/services/{key}/impact", get(get_service_impact::handle))
        .route(
            "/services/{key}/dependencies",
            put(put_dependencies::handle),
        )
        .route("/sources/{name}/services", put(sync_services::handle))
}
