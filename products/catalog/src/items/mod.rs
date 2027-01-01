//! Items: services and every other thing. `/v1/services` is a view of those of kind
//! `service` and uses the functions here.

mod domain;
mod http;
mod store;
pub mod tools;

use axum::{Router, routing::get};
use sqlx::PgPool;

pub use domain::{Description, Item, Kind, Properties, SetByHand, check_kind, parse_name};
pub use http::{Fields, Filter, find, save, taken, unknown};
pub use store::{lock_organisation, read, set_by_hand, workspace_of};

pub fn routes() -> Router<PgPool> {
    Router::new().route("/items", get(http::list)).route(
        "/items/{key}",
        get(http::get).put(http::put).delete(http::delete),
    )
}
