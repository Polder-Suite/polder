//! The queries on pages. What is saved comes from [`super::domain`].

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use polder_core::{access::ChangeableWorkspace, auth::Actor, error::ApiError};
use serde::Serialize;
use sqlx::PgConnection;

use super::{
    domain::{Draft, Kind, PageBody, Place, Services, Title},
    emoji::Emoji,
};

macro_rules! summary_columns {
    () => {
        "seq, id, workspace_id,
         (SELECT key FROM workspaces w WHERE w.id = pages.workspace_id) AS workspace,
         collection_id AS collection,
         title, emoji, parent, position, kind, services, revision,
         created_by, created_actor, created_at, updated_by, updated_actor, updated_at,
         archived_at, '/pages/' || id AS link"
    };
}

/// A page without its text, as in lists.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct Summary {
    #[serde(skip)]
    pub seq: i64,
    pub id: String,
    #[serde(skip)]
    pub workspace_id: String,
    /// The key of its workspace.
    pub workspace: String,
    /// The id of its collection.
    pub collection: String,
    pub title: Title,
    /// One emoji in front of the title.
    pub emoji: Option<Emoji>,
    pub parent: Option<String>,
    pub position: i32,
    #[sqlx(try_from = "String")]
    pub kind: Kind,
    pub services: Services,
    pub revision: i32,
    /// The writer, or whom an agent wrote it for. Empty for a service.
    pub created_by: Option<String>,
    /// `person`, `agent` or `service`.
    pub created_actor: String,
    pub created_at: DateTime<Utc>,
    pub updated_by: Option<String>,
    pub updated_actor: String,
    pub updated_at: DateTime<Utc>,
    pub archived_at: Option<DateTime<Utc>>,
    /// The path in the screens of Docs.
    pub link: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct Page {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub summary: Summary,
    /// Markdown.
    pub body: PageBody,
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no page {id}"),
        "Find it with GET /v1/search?q={text} or GET /v1/pages",
    )
}

/// The page, if the actor may see it.
pub(crate) async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Page, ApiError> {
    let page = load(connection, &actor.organisation_id, id).await?;
    if !actor.may_read(Some(&page.summary.workspace_id)) {
        return Err(unknown(id));
    }
    Ok(page)
}

/// The page, whoever asks. Only for what moves along with a page that was read.
pub(super) async fn load(
    connection: &mut PgConnection,
    organisation_id: &str,
    id: &str,
) -> Result<Page, ApiError> {
    let page: Option<Page> = sqlx::query_as(concat!(
        "SELECT body, ",
        summary_columns!(),
        " FROM pages WHERE organisation_id = $1 AND id = $2"
    ))
    .bind(organisation_id)
    .bind(id)
    .fetch_optional(connection)
    .await?;
    page.ok_or_else(|| unknown(id))
}

/// Which pages a list has.
pub(super) struct Wanted {
    pub workspace_id: Option<String>,
    /// The id of a collection.
    pub collection: Option<String>,
    pub kind: Option<Kind>,
    pub service: Option<String>,
    /// Only the archived pages, and otherwise only the others.
    pub archived: bool,
    /// The cursor.
    pub before: Option<i64>,
    pub limit: i64,
}

/// Newest first, in the order they were made.
pub(super) async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    wanted: Wanted,
) -> Result<Vec<Summary>, sqlx::Error> {
    sqlx::query_as(concat!(
        "SELECT ",
        summary_columns!(),
        " FROM pages
          WHERE organisation_id = $1
            AND ($2::text IS NULL OR workspace_id = $2)
            AND ($3::text IS NULL OR kind = $3)
            AND ($4::text IS NULL OR $4 = ANY(services))
            AND (archived_at IS NOT NULL) = $5
            AND ($6::bigint IS NULL OR seq < $6)
            AND ($8::text[] IS NULL OR workspace_id = ANY($8))
            AND ($9::text IS NULL OR collection_id = $9)
          ORDER BY seq DESC LIMIT $7"
    ))
    .bind(&actor.organisation_id)
    .bind(wanted.workspace_id)
    .bind(wanted.kind.map(Kind::as_str))
    .bind(wanted.service)
    .bind(wanted.archived)
    .bind(wanted.before)
    .bind(wanted.limit)
    .bind(actor.readable())
    .bind(wanted.collection)
    .fetch_all(connection)
    .await
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct TreePage {
    pub id: String,
    title: String,
    emoji: Option<String>,
    kind: String,
    link: String,
    workspace: String,
    collection: String,
    #[serde(skip)]
    pub parent: Option<String>,
}

/// Every page that is not archived, in order: of one workspace or collection, or of all
/// of them, workspace after workspace and collection after collection.
pub(super) async fn tree(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: Option<&str>,
    collection: Option<&str>,
) -> Result<Vec<TreePage>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id, p.title, p.emoji, p.kind, '/pages/' || p.id AS link, w.key AS workspace,
             p.collection_id AS collection, p.parent
         FROM pages p
         JOIN workspaces w ON w.id = p.workspace_id
         JOIN collections c ON c.id = p.collection_id
         WHERE p.organisation_id = $1 AND p.archived_at IS NULL
           AND ($2::text IS NULL OR p.workspace_id = $2)
           AND ($3::text[] IS NULL OR p.workspace_id = ANY($3))
           AND ($4::text IS NULL OR p.collection_id = $4)
         ORDER BY lower(w.name), w.key, lower(c.name), c.id, p.position, p.id",
    )
    .bind(&actor.organisation_id)
    .bind(workspace_id)
    .bind(actor.readable())
    .bind(collection)
    .fetch_all(connection)
    .await
}

/// The pages of a collection that are not archived, each with its parent. With `page`
/// and what is under it, which may come from another collection.
pub(super) async fn parents(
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

pub(super) async fn is_in_collection(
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

/// The ids of the workspace and the collection of a page, whoever asks.
pub(super) async fn place_of(
    connection: &mut PgConnection,
    organisation_id: &str,
    page: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT workspace_id, collection_id FROM pages
         WHERE organisation_id = $1 AND id = $2",
    )
    .bind(organisation_id)
    .bind(page)
    .fetch_optional(connection)
    .await
}

/// The ids of the pages with this parent, in order. Without a parent those at the top
/// of the collection.
pub(super) async fn siblings(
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
pub(super) async fn number(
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

/// The ids of everything under a page, also the archived pages.
pub(super) async fn under(
    connection: &mut PgConnection,
    organisation_id: &str,
    id: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "WITH RECURSIVE under AS (
             SELECT id FROM pages WHERE organisation_id = $1 AND parent = $2
             UNION
             SELECT p.id FROM pages p JOIN under u ON p.parent = u.id
             WHERE p.organisation_id = $1)
         SELECT id FROM under ORDER BY id",
    )
    .bind(organisation_id)
    .bind(id)
    .fetch_all(connection)
    .await
}

pub(super) async fn insert(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    id: &str,
    draft: &Draft,
    place: &Place,
) -> Result<Page, sqlx::Error> {
    sqlx::query_as(concat!(
        "INSERT INTO pages
            (id, organisation_id, workspace_id, title, body, parent, position, kind, services,
             created_by, created_actor, created_at, updated_by, updated_actor, updated_at,
             collection_id, emoji)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $10, $11, $12, $13, $14)
         RETURNING body, ",
        summary_columns!()
    ))
    .bind(id)
    .bind(&actor.organisation_id)
    .bind(workspace.id())
    .bind(&draft.title)
    .bind(&draft.body)
    .bind(&place.parent)
    .bind(place.position as i32)
    .bind(draft.kind.as_str())
    .bind(&draft.services)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .bind(&place.collection)
    .bind(&draft.emoji)
    .fetch_one(connection)
    .await
}

/// Saves the page as the next revision, in this workspace.
pub(super) async fn update(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    page: &Page,
) -> Result<Page, sqlx::Error> {
    let is = &page.summary;
    sqlx::query_as(concat!(
        "UPDATE pages SET title = $3, body = $4, parent = $5, position = $6, kind = $7,
             services = $8, archived_at = $9, updated_by = $10, updated_actor = $11,
             updated_at = $12, workspace_id = $13, collection_id = $14, emoji = $15,
             revision = revision + 1
         WHERE organisation_id = $1 AND id = $2
         RETURNING body, ",
        summary_columns!()
    ))
    .bind(&actor.organisation_id)
    .bind(&is.id)
    .bind(&is.title)
    .bind(&page.body)
    .bind(&is.parent)
    .bind(is.position)
    .bind(is.kind.as_str())
    .bind(&is.services)
    .bind(is.archived_at)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .bind(workspace.id())
    .bind(&is.collection)
    .bind(&is.emoji)
    .fetch_one(connection)
    .await
}
