//! The organisations of one account at the sign-in provider. It is another person in each of them, and a
//! session is for one of those.

mod http;
mod store;

use axum::{
    Router,
    routing::{get, put},
};
use sqlx::PgPool;

pub(crate) use store::{enter, last_used, lock_accounts, person_in};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/session/organisations", get(http::list))
        .route("/session/organisation", put(http::switch))
        .route("/organisation", put(http::rename))
}
