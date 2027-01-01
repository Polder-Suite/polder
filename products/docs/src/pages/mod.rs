//! Pages and runbooks, and how they hang together.

mod actions;
mod domain;
mod edits;
mod emoji;
mod http;
mod store;
pub(crate) mod tools;
mod tree;

use axum::{
    Router,
    routing::{get, post},
};
use sqlx::PgPool;

pub(crate) use actions::{check_editor, check_not_archived, save};
pub(crate) use domain::{Kind, PageBody, Services, Title};
pub(crate) use edits::{Edit, Edits, apply, apply_to_page};
pub(crate) use emoji::Emoji;
pub(crate) use http::{Full, check_revision, revision_etag};
pub(crate) use store::{Page, read};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/tree", get(http::tree))
        .route("/pages", get(http::list).post(http::post))
        .route("/pages/{id}", get(http::get).patch(http::patch))
        .route("/pages/{id}/archive", post(http::archive))
        .route("/pages/{id}/unarchive", post(http::unarchive))
        .route("/runbooks", get(http::runbooks))
}
