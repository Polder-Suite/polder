//! Teams, which own items. They are of the whole organisation and in no workspace.

pub(crate) mod list_teams;
pub(crate) mod save_team;

use axum::{
    Router,
    routing::{get, put},
};
use sqlx::PgPool;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/teams", get(list_teams::handle))
        .route("/teams/{key}", put(save_team::handle))
}
