//! Hides a page from the tree, search and runbooks: `POST /v1/pages/{id}/archive`.
//! Nothing is lost.

use crate::domain::emoji::Emoji;
use crate::domain::page::{Kind, PageBody, Services, Title};
use crate::domain::passages::{Section, outline};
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
    let page = if old.archived_at.is_some() {
        old
    } else {
        let collection = &old.collection;
        let under = siblings(&mut transaction, organisation, collection, Some(&id)).await?;
        if !under.is_empty() {
            return Err(ApiError::conflict(
                "page_has_children",
                format!("There are {} pages under this one", under.len()),
                "Move or archive those first, so that none of them disappears unnoticed",
            ));
        }
        leave(&mut transaction, organisation, &workspace, &old).await?;
        let page = mark_archived(&mut transaction, &actor, &workspace, &id).await?;
        let changed = ["archived_at"];
        remember(&mut transaction, &actor, &workspace, &page, &changed).await?;
        page
    };
    transaction.commit().await?;
    Ok(answer(page))
}

/// Saves the page as the next revision.
async fn mark_archived(
    connection: &mut PgConnection,
    actor: &Actor,
    _: &ChangeableWorkspace,
    id: &str,
) -> Result<Page, sqlx::Error> {
    sqlx::query_as(concat!(
        "UPDATE pages SET archived_at = $5, updated_by = $3, updated_actor = $4,
             updated_at = $5, revision = revision + 1
         WHERE organisation_id = $1 AND id = $2
         RETURNING ",
        columns!()
    ))
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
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

/// Closes the gap that a page leaves behind.
async fn leave(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace: &ChangeableWorkspace,
    page: &Page,
) -> Result<(), sqlx::Error> {
    let parent = page.parent.as_deref();
    let mut order = siblings(connection, organisation_id, &page.collection, parent).await?;
    order.retain(|id| *id != page.id);
    number(connection, organisation_id, workspace, &order).await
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

/// Numbers pages from 0. A page that only shifts gets no new revision. The workspace is
/// only asked for as the proof that it may be changed.
async fn number(
    connection: &mut PgConnection,
    organisation_id: &str,
    _: &ChangeableWorkspace,
    order: &[String],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE pages p SET position = new.place - 1
         FROM unnest($2::text[]) WITH ORDINALITY AS new (id, place)
         WHERE p.organisation_id = $1 AND p.id = new.id AND p.position <> new.place - 1",
    )
    .bind(organisation_id)
    .bind(order)
    .execute(connection)
    .await?;
    Ok(())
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
    .bind("archived")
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
        "page.archived",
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
