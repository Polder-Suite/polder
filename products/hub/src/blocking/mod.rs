//! Blocking and unblocking people in Polder Hub.
//!
//! Blocking stops new sign-ins in Hub immediately and revokes the person's sessions and
//! personal/agent tokens here. Products check Hub periodically and revoke the
//! person's sessions and personal/agent tokens there too.

mod http;
mod store;

use axum::{
    Router,
    routing::{get, put},
};
use sqlx::PgPool;

pub(crate) use store::is_blocked;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/people/blocked", get(http::list))
        .route(
            "/people/{key}/block",
            put(http::block).delete(http::unblock),
        )
}
