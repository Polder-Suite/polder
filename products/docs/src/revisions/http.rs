//! The routes for revisions.

use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use polder_core::{auth::Actor, error::ApiError, http::Query};
use sqlx::PgPool;

use super::{
    domain::Action,
    store::{self, Entry, Revision},
};
use crate::{
    pages::{self, Full, check_revision, revision_etag},
    shared::{List, ListQuery, cursor, cut, limit_of, lock_organisation},
};

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Query(query): Query<ListQuery>,
) -> Result<Json<List<Entry>>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    pages::read(&mut connection, &actor, &id).await?;
    let limit = limit_of(query.limit);
    let before = cursor(query.cursor.as_deref())?;
    let entries = store::list(&mut connection, &actor, &id, before, limit + 1).await?;
    Ok(Json(cut(entries, limit, |entry| {
        entry.revision.to_string()
    })))
}

pub(super) async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((id, revision)): Path<(String, String)>,
) -> Result<Json<Revision>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    pages::read(&mut connection, &actor, &id).await?;
    store::read(&mut connection, &actor, &id, &revision)
        .await
        .map(Json)
}

/// Makes a new revision with the title, emoji, text, kind and services of an old one.
/// The page stays where it is, because its old parent may be gone.
pub(super) async fn restore(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((id, revision)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("pages:write")?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let old = pages::read(&mut transaction, &actor, &id).await?;
    let workspace = pages::check_editor(&mut transaction, &actor, &old).await?;
    pages::check_not_archived(&old)?;
    check_revision(&headers, old.summary.revision)?;
    let Revision { entry, body } = store::read(&mut transaction, &actor, &id, &revision).await?;
    let mut new = old.clone();
    new.body = body;
    new.summary.title = entry.title;
    new.summary.emoji = entry.emoji;
    new.summary.kind = entry.kind;
    new.summary.services = entry.services;
    let action = Action::Restored(entry.revision);
    let page = pages::save(
        &mut transaction,
        &actor,
        &workspace,
        &old,
        new,
        action,
        None,
    )
    .await?;
    transaction.commit().await?;
    Ok((revision_etag(page.summary.revision), Json(Full::from(page))))
}
