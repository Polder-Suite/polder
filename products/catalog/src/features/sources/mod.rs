//! Sources, such as a cloud, that say which items they see. Each replaces all that it
//! knows with every sync.

pub(crate) mod sync_items;

use axum::{Router, routing::put};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/sources/{name}/items", put(sync_items::handle))
}
