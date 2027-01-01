//! Sources, such as a cloud, that say which items they see. Each replaces all that it
//! knows with every sync.

mod domain;
mod http;
mod store;

use axum::{Router, routing::put};
use sqlx::PgPool;

pub use http::{SyncResult, Synced, sync};
pub use store::seen_by;

pub fn routes() -> Router<PgPool> {
    Router::new().route("/sources/{name}/items", put(http::put))
}
