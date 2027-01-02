//! Makes a new revision with the title, emoji, text, kind and services of an old one:
//! `POST /v1/pages/{id}/revisions/{revision}/restore`. The page stays where it is, because
//! its old parent may be gone.

use crate::domain::emoji::Emoji;
use crate::domain::page::{Kind, PageBody, Services, Title, check_not_archived};
use crate::domain::passages::{Section, outline, searchable, split};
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

/// What comes back of an old revision.
#[derive(sqlx::FromRow)]
struct Old {
    revision: i32,
    title: Title,
    emoji: Option<Emoji>,
    #[sqlx(try_from = "String")]
    kind: Kind,
    services: Services,
    body: PageBody,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((id, revision)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("pages:write")?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let page = read(&mut transaction, &actor, &id).await?;
    // A person, or an agent acting for one.
    actor.person()?;
    let workspace = actor.changeable_workspace(Some(&page.workspace_id))?;
    check_not_archived(&page.id, page.archived_at)?;
    check_revision(&headers, page.revision)?;
    let old = read_old(&mut transaction, &actor, &id, &revision).await?;
    let changed: Vec<&str> = [
        ("title", page.title != old.title),
        ("emoji", page.emoji != old.emoji),
        ("body", page.body != old.body),
        ("kind", page.kind != old.kind),
        ("services", page.services != old.services),
    ]
    .into_iter()
    .filter_map(|(name, differs)| differs.then_some(name))
    .collect();
    let page = if changed.is_empty() {
        page
    } else {
        let page = write(&mut transaction, &actor, &workspace, &id, &old).await?;
        if changed.contains(&"title") || changed.contains(&"body") {
            index(&mut transaction, &actor.organisation_id, &workspace, &page).await?;
        }
        let from = old.revision;
        remember(&mut transaction, &actor, &workspace, &page, from, &changed).await?;
        page
    };
    transaction.commit().await?;
    Ok(answer(page))
}

/// `revision` is the number, such as `41`. One that was written in a hidden workspace is
/// not there.
async fn read_old(
    connection: &mut PgConnection,
    actor: &Actor,
    page: &str,
    revision: &str,
) -> Result<Old, ApiError> {
    let found: Option<Old> = match revision.parse::<i32>() {
        Ok(number) => {
            sqlx::query_as(
                "SELECT revision, title, emoji, kind, services, body FROM revisions
                 WHERE organisation_id = $1 AND page = $2 AND revision = $3
                   AND ($4::text[] IS NULL OR written_in IS NULL OR written_in = ANY($4))",
            )
            .bind(&actor.organisation_id)
            .bind(page)
            .bind(number)
            .bind(actor.readable())
            .fetch_optional(connection)
            .await?
        }
        Err(_) => None,
    };
    found.ok_or_else(|| no_revision(page, revision))
}

fn no_revision(page: &str, revision: &str) -> ApiError {
    ApiError::not_found(
        format!("The page {page} has no revision {revision}"),
        format!("Read the numbers with GET /v1/pages/{page}/revisions"),
    )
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

/// Saves the page as the next revision.
async fn write(
    connection: &mut PgConnection,
    actor: &Actor,
    _: &ChangeableWorkspace,
    id: &str,
    old: &Old,
) -> Result<Page, sqlx::Error> {
    sqlx::query_as(concat!(
        "UPDATE pages SET title = $3, body = $4, kind = $5, services = $6, emoji = $7,
             updated_by = $8, updated_actor = $9, updated_at = $10, revision = revision + 1
         WHERE organisation_id = $1 AND id = $2
         RETURNING ",
        columns!()
    ))
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(&old.title)
    .bind(&old.body)
    .bind(old.kind.as_str())
    .bind(&old.services)
    .bind(&old.emoji)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .fetch_one(connection)
    .await
}

/// Fills `passages` again from the title and text of a page. The workspace is only asked
/// for as the proof that it may be changed.
async fn index(
    connection: &mut PgConnection,
    organisation_id: &str,
    _: &ChangeableWorkspace,
    page: &Page,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM passages WHERE organisation_id = $1 AND page = $2")
        .bind(organisation_id)
        .bind(&page.id)
        .execute(&mut *connection)
        .await?;
    let mut headings = Vec::new();
    let mut anchors = Vec::new();
    let mut heading_words = Vec::new();
    let mut texts = Vec::new();
    let mut text_words = Vec::new();
    for passage in split(page.body.as_str()) {
        let mut words = passage.under.join("\n");
        if let Some(heading) = &passage.heading {
            words.push('\n');
            words.push_str(&heading.text);
        }
        heading_words.push(searchable(&words));
        let (heading, anchor) = passage.heading.map(|h| (h.text, h.anchor)).unzip();
        headings.push(heading);
        anchors.push(anchor);
        text_words.push(searchable(&passage.text));
        texts.push(passage.text);
    }
    sqlx::query(
        "INSERT INTO passages (organisation_id, page, position, heading, anchor, text, words)
         SELECT $1, $2, new.place - 1, new.heading, new.anchor, new.text,
             setweight(to_tsvector('english', $3), 'A')
             || setweight(to_tsvector('english', new.heading_words), 'B')
             || setweight(to_tsvector('english', new.text_words), 'D')
         FROM unnest($4::text[], $5::text[], $6::text[], $7::text[], $8::text[])
             WITH ORDINALITY AS new (heading, anchor, heading_words, text, text_words, place)",
    )
    .bind(organisation_id)
    .bind(&page.id)
    .bind(searchable(page.title.as_str()))
    .bind(headings)
    .bind(anchors)
    .bind(heading_words)
    .bind(texts)
    .bind(text_words)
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
    restored_from: i32,
    changed: &[&str],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO revisions
            (organisation_id, page, revision, action, changed, title, body, parent, position, kind,
             services, restored_from, person_key, actor, at, written_in, emoji)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
    )
    .bind(&actor.organisation_id)
    .bind(&page.id)
    .bind(page.revision)
    .bind("restored")
    .bind(changed)
    .bind(&page.title)
    .bind(&page.body)
    .bind(&page.parent)
    .bind(page.position)
    .bind(page.kind.as_str())
    .bind(&page.services)
    .bind(restored_from)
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
        "page.restored",
        &page.id,
        json!({
            "revision": page.revision,
            "changed": changed,
            "suggestion": null,
            "restored_from": restored_from,
        }),
    )
    .await
}
