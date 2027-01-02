//! Brings a page back: `POST /v1/pages/{id}/unarchive`. It is the last one under its old
//! parent, or at the top of the collection when that parent cannot be used any more.

use crate::domain::emoji::Emoji;
use crate::domain::page::{Kind, PageBody, Services, Title};
use crate::domain::passages::{Section, outline};
use crate::domain::tree::{check_parent as allowed_parent, place};
use crate::shared::lock_organisation;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use polder_core::access::ChangeableWorkspace;
use polder_core::audit;
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use serde::Serialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use std::collections::HashMap;

/// The columns of a page.
macro_rules! columns {
    () => {
        "id, workspace_id,
         (SELECT key FROM workspaces w WHERE w.id = pages.workspace_id) AS workspace,
         collection_id AS collection,
         title, emoji, parent, position, kind, services, revision,
         created_by, created_actor, created_at, updated_by, updated_actor, updated_at,
         archived_at, '/pages/' || id AS link, body"
    };
}

#[derive(Serialize, sqlx::FromRow)]
struct Page {
    id: String,
    #[serde(skip)]
    workspace_id: String,
    /// The key of its workspace.
    workspace: String,
    /// The id of its collection.
    collection: String,
    title: Title,
    /// One emoji in front of the title.
    emoji: Option<Emoji>,
    parent: Option<String>,
    position: i32,
    #[sqlx(try_from = "String")]
    kind: Kind,
    services: Services,
    revision: i32,
    /// The writer, or whom an agent wrote it for. Empty for a service.
    created_by: Option<String>,
    /// `person`, `agent` or `service`.
    created_actor: String,
    created_at: DateTime<Utc>,
    updated_by: Option<String>,
    updated_actor: String,
    updated_at: DateTime<Utc>,
    archived_at: Option<DateTime<Utc>>,
    /// The path in the screens of Docs.
    link: String,
    /// Markdown.
    body: PageBody,
}

/// A page with its headings, so that the screens use the same anchors.
#[derive(Serialize)]
struct Full {
    #[serde(flatten)]
    page: Page,
    sections: Vec<Section>,
}

/// The answer for one page.
fn answer(page: Page) -> impl IntoResponse + use<> {
    let etag = [(header::ETAG, format!("\"rev-{}\"", page.revision))];
    let sections = outline(page.body.as_str());
    (etag, Json(Full { page, sections }))
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    archiver(&actor)?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let old = read(&mut transaction, &actor, &id).await?;
    let workspace = actor.changeable_workspace(Some(&old.workspace_id))?;
    check_revision(&headers, old.revision)?;
    let page = if old.archived_at.is_none() {
        old
    } else {
        let collection = &old.collection;
        let mut parent = old.parent.as_deref();
        if let Some(asked) = parent {
            let all = parents(&mut transaction, organisation, collection, None).await?;
            let there = is_in_collection(&mut transaction, organisation, collection, asked).await?;
            if !there || allowed_parent(&all, None, asked).is_err() {
                parent = None;
            }
        }
        let there = siblings(&mut transaction, organisation, collection, parent).await?;
        let position = place(there, &id, None).1 as i32;
        let changed: Vec<&str> = [
            ("parent", old.parent.as_deref() != parent),
            ("position", old.position != position),
            ("archived_at", true),
        ]
        .into_iter()
        .filter_map(|(name, differs)| differs.then_some(name))
        .collect();
        let page = bring_back(&mut transaction, &actor, &workspace, &id, parent, position).await?;
        remember(&mut transaction, &actor, &workspace, &page, &changed).await?;
        page
    };
    transaction.commit().await?;
    Ok(answer(page))
}

/// Saves the page as the next revision.
async fn bring_back(
    connection: &mut PgConnection,
    actor: &Actor,
    _: &ChangeableWorkspace,
    id: &str,
    parent: Option<&str>,
    position: i32,
) -> Result<Page, sqlx::Error> {
    sqlx::query_as(concat!(
        "UPDATE pages SET archived_at = NULL, parent = $6, position = $7, updated_by = $3,
             updated_actor = $4, updated_at = $5, revision = revision + 1
         WHERE organisation_id = $1 AND id = $2
         RETURNING ",
        columns!()
    ))
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .bind(parent)
    .bind(position)
    .fetch_one(connection)
    .await
}

/// Who may make a page disappear: a person or their agent.
fn archiver(actor: &Actor) -> Result<(), ApiError> {
    actor.require("pages:write")?;
    actor.person()?;
    Ok(())
}

/// Checks `If-Match` against the current revision when it is sent.
fn check_revision(headers: &HeaderMap, revision: i32) -> Result<(), ApiError> {
    let Some(expected) = headers.get(header::IF_MATCH) else {
        return Ok(());
    };
    if expected == "*" || expected.as_bytes() == format!("\"rev-{revision}\"").as_bytes() {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::PRECONDITION_FAILED,
        "changed_by_someone_else",
        format!("This page is at \"rev-{revision}\" now, which is not the revision you sent"),
        "Read it again, apply your change and send the new ETag in If-Match",
    ))
}

/// The page, if the actor may see it.
async fn read(connection: &mut PgConnection, actor: &Actor, id: &str) -> Result<Page, ApiError> {
    let page: Option<Page> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM pages WHERE organisation_id = $1 AND id = $2
            AND ($3::text[] IS NULL OR workspace_id = ANY($3))"
    ))
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    page.ok_or_else(|| unknown(id))
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no page {id}"),
        "Find it with GET /v1/search?q={text} or GET /v1/pages",
    )
}

/// The pages of a collection that are not archived, each with its parent. With `page`
/// and what is under it, which may come from another collection.
async fn parents(
    connection: &mut PgConnection,
    organisation_id: &str,
    collection_id: &str,
    page: Option<&str>,
) -> Result<HashMap<String, Option<String>>, sqlx::Error> {
    let parents: Vec<(String, Option<String>)> = sqlx::query_as(
        "WITH RECURSIVE moved AS (
             SELECT id FROM pages WHERE organisation_id = $1 AND id = $3
             UNION
             SELECT p.id FROM pages p JOIN moved m ON p.parent = m.id
             WHERE p.organisation_id = $1)
         SELECT id, parent FROM pages
         WHERE organisation_id = $1 AND archived_at IS NULL
           AND (collection_id = $2 OR id IN (SELECT id FROM moved))",
    )
    .bind(organisation_id)
    .bind(collection_id)
    .bind(page)
    .fetch_all(connection)
    .await?;
    Ok(parents.into_iter().collect())
}

async fn is_in_collection(
    connection: &mut PgConnection,
    organisation_id: &str,
    collection_id: &str,
    page: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages
         WHERE organisation_id = $1 AND collection_id = $2 AND id = $3)",
    )
    .bind(organisation_id)
    .bind(collection_id)
    .bind(page)
    .fetch_one(connection)
    .await
}

/// The ids of the pages with this parent, in order. Without a parent those at the top
/// of the collection.
async fn siblings(
    connection: &mut PgConnection,
    organisation_id: &str,
    collection_id: &str,
    parent: Option<&str>,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM pages
         WHERE organisation_id = $1 AND collection_id = $2 AND parent IS NOT DISTINCT FROM $3
           AND archived_at IS NULL
         ORDER BY position, id",
    )
    .bind(organisation_id)
    .bind(collection_id)
    .bind(parent)
    .fetch_all(connection)
    .await
}

/// Keeps the whole page as it is now.
async fn remember(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    page: &Page,
    changed: &[&str],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO revisions
            (organisation_id, page, revision, action, changed, title, body, parent, position, kind,
             services, person_key, actor, at, written_in, emoji)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
    )
    .bind(&actor.organisation_id)
    .bind(&page.id)
    .bind(page.revision)
    .bind("unarchived")
    .bind(changed)
    .bind(&page.title)
    .bind(&page.body)
    .bind(&page.parent)
    .bind(page.position)
    .bind(page.kind.as_str())
    .bind(&page.services)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(page.updated_at)
    .bind(workspace.id())
    .bind(&page.emoji)
    .execute(&mut *connection)
    .await?;
    audit::record(
        connection,
        actor,
        "page.unarchived",
        &page.id,
        json!({
            "revision": page.revision,
            "changed": changed,
            "suggestion": null,
            "restored_from": null,
        }),
    )
    .await
}
