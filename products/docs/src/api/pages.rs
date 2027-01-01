//! Pages and runbooks.

use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{
    audit,
    auth::{Actor, ActorKind},
    error::ApiError,
    http::{Body, Query, check_key},
    id,
    workspaces::{self, Workspace},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use super::{
    List, MAX_BODY, apply_edits, check_revision, collections, cursor, cut, edits_of, limited,
    lock_organisation, not_null, note_of, nullable, require_if_match, required, revision_etag,
    workspaces::agents_edit_directly,
};
use crate::{
    edits::{self, Edit},
    emoji,
    passages::{self, Passage},
    tree::{self, MAX_DEPTH, Refusal},
};

const MAX_TITLE: usize = 200;
const MAX_SERVICES: usize = 20;
/// The most characters in one emoji: a family with skin tones has eleven.
const MAX_EMOJI: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Page,
    Runbook,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Runbook => "runbook",
        }
    }
}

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
pub struct Summary {
    #[serde(skip)]
    seq: i64,
    pub id: String,
    #[serde(skip)]
    pub(crate) workspace_id: String,
    /// The key of its workspace.
    pub workspace: String,
    /// The id of its collection.
    pub collection: String,
    pub title: String,
    /// One emoji in front of the title.
    pub emoji: Option<String>,
    pub parent: Option<String>,
    pub position: i32,
    pub kind: String,
    pub services: Vec<String>,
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
pub struct Page {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub summary: Summary,
    /// Markdown.
    pub body: String,
}

/// A heading that a link can point to.
#[derive(Serialize)]
pub struct Section {
    pub heading: String,
    pub level: u8,
    pub anchor: String,
}

/// A page with its headings, so that the screens use the same anchors.
#[derive(Serialize)]
pub struct Full {
    #[serde(flatten)]
    pub page: Page,
    pub sections: Vec<Section>,
}

impl From<Page> for Full {
    fn from(page: Page) -> Self {
        let sections = sections(&passages::split(&page.body));
        Self { page, sections }
    }
}

pub(crate) fn sections(passages: &[Passage]) -> Vec<Section> {
    passages
        .iter()
        .filter_map(|passage| passage.heading.clone())
        .map(|heading| Section {
            heading: heading.text,
            level: heading.level,
            anchor: heading.anchor,
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewPage {
    /// The key of a workspace. Left out is that of the parent, or else the only one.
    workspace: Option<String>,
    /// The id of a collection. Left out is that of the parent, or else the only one.
    collection: Option<String>,
    title: String,
    /// One emoji in front of the title.
    emoji: Option<String>,
    body: Option<String>,
    parent: Option<String>,
    /// The place among the pages with the same parent, from 0. Left out is last.
    position: Option<u32>,
    kind: Option<Kind>,
    services: Option<Vec<String>>,
    note: Option<String>,
}

/// Only what is sent changes.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Changes {
    #[serde(default)]
    edits: Vec<Edit>,
    note: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    title: Option<Option<String>>,
    /// Null takes it away.
    #[serde(default, deserialize_with = "nullable")]
    emoji: Option<Option<String>>,
    /// Moves the page with everything under it. Without a parent it goes to the top.
    #[serde(default, deserialize_with = "nullable")]
    workspace: Option<Option<String>>,
    /// Moves the page with everything under it. Without a parent it goes to the top.
    #[serde(default, deserialize_with = "nullable")]
    collection: Option<Option<String>>,
    /// Null puts it at the top of the collection.
    #[serde(default, deserialize_with = "nullable")]
    parent: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    position: Option<Option<u32>>,
    #[serde(default, deserialize_with = "nullable")]
    kind: Option<Option<Kind>>,
    #[serde(default, deserialize_with = "nullable")]
    services: Option<Option<Vec<String>>>,
}

/// What a revision says about how it was made.
pub(crate) struct Why<'a> {
    pub action: &'static str,
    pub note: Option<&'a str>,
    pub suggestion: Option<&'a str>,
    pub restored_from: Option<i32>,
}

impl<'a> Why<'a> {
    pub fn new(action: &'static str, note: Option<&'a str>) -> Self {
        Self {
            action,
            note,
            suggestion: None,
            restored_from: None,
        }
    }
}

pub fn unknown(id: &str) -> ApiError {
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
async fn load(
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

pub(crate) fn check_not_archived(page: &Page) -> Result<(), ApiError> {
    if page.summary.archived_at.is_none() {
        return Ok(());
    }
    let id = &page.summary.id;
    Err(ApiError::conflict(
        "page_archived",
        format!("The page {id} is archived"),
        format!("Bring it back first with POST /v1/pages/{id}/unarchive"),
    ))
}

/// Who may change this page: a person, or an agent acting for one where the
/// workspace allows that.
pub(crate) async fn check_editor(
    connection: &mut PgConnection,
    actor: &Actor,
    page: &Page,
) -> Result<(), ApiError> {
    actor.require("pages:write")?;
    actor.person()?;
    actor.require_change(Some(&page.summary.workspace_id))?;
    if actor.kind != ActorKind::Agent {
        return Ok(());
    }
    let Summary {
        id,
        workspace,
        workspace_id,
        ..
    } = &page.summary;
    if agents_edit_directly(connection, &actor.organisation_id, workspace_id).await? {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "agent_must_suggest",
        format!("An agent cannot change an existing page in the workspace {workspace}"),
        format!(
            "Propose the change with POST /v1/pages/{id}/suggestions or the tool suggest_edit. \
             A person accepts it."
        ),
    ))
}

fn emoji_of(asked: Option<String>) -> Result<Option<String>, ApiError> {
    if let Some(asked) = &asked
        && (asked.chars().count() > MAX_EMOJI || !emoji::is_one(asked))
    {
        return Err(ApiError::invalid(
            "The emoji is not one emoji",
            "Send one emoji, such as 🚀, or leave it out",
        ));
    }
    Ok(asked)
}

fn services_of(asked: Vec<String>) -> Result<Vec<String>, ApiError> {
    if asked.len() > MAX_SERVICES {
        return Err(ApiError::invalid(
            "There are too many services",
            format!("Use at most {MAX_SERVICES} services"),
        ));
    }
    let mut services: Vec<String> = Vec::new();
    for service in asked {
        check_key("service", &service)?;
        if !services.contains(&service) {
            services.push(service);
        }
    }
    Ok(services)
}

/// Checks that a page can go under a parent in a collection. A new page is `None`.
async fn check_parent(
    connection: &mut PgConnection,
    organisation_id: &str,
    collection_id: &str,
    page: Option<&str>,
    parent: &str,
) -> Result<(), ApiError> {
    // With what is under the page, which may come from another collection.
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
    .fetch_all(&mut *connection)
    .await?;
    let parents: HashMap<_, _> = parents.into_iter().collect();
    // A page that comes from elsewhere does not make a page there a parent.
    let is_there: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages
         WHERE organisation_id = $1 AND collection_id = $2 AND id = $3)",
    )
    .bind(organisation_id)
    .bind(collection_id)
    .bind(parent)
    .fetch_one(connection)
    .await?;
    let there = if is_there {
        Ok(())
    } else {
        Err(Refusal::UnknownParent)
    };
    let checked = tree::check_parent(&parents, page, parent).and(there);
    checked.map_err(|refusal| match refusal {
        Refusal::UnknownParent => unknown_parent(parent),
        Refusal::Cycle => ApiError::conflict(
            "page_under_itself",
            format!("{parent} is this page, or is somewhere under it"),
            "Choose a parent outside of this page, or move that one away first",
        ),
        Refusal::TooDeep => ApiError::conflict(
            "tree_too_deep",
            format!("That goes more than {MAX_DEPTH} pages deep"),
            "Choose a parent that is higher in the tree",
        ),
    })
}

fn unknown_parent(parent: &str) -> ApiError {
    ApiError::invalid(
        format!("The collection has no page {parent} to put this under"),
        "Use a page from GET /v1/tree. A parent is in the same collection and is not archived.",
    )
}

/// The workspace and collection of a new page: those of its parent, or else the ones
/// for something new. The caller holds the lock of the organisation.
async fn place_of_new(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: Option<&str>,
    collection: Option<&str>,
    parent: Option<&str>,
) -> Result<(String, String), ApiError> {
    let organisation_id = &actor.organisation_id;
    let named = match collection {
        Some(id) => Some(collections::find(connection, actor, id).await?),
        None => None,
    };
    let (workspace_id, collection_id) = if let Some(parent) = parent {
        let found: Option<(String, String)> = sqlx::query_as(
            "SELECT workspace_id, collection_id FROM pages
             WHERE organisation_id = $1 AND id = $2",
        )
        .bind(organisation_id)
        .bind(parent)
        .fetch_optional(&mut *connection)
        .await?;
        let (workspace_id, collection_id) = found
            .filter(|(workspace_id, _)| actor.may_read(Some(workspace_id)))
            .ok_or_else(|| unknown_parent(parent))?;
        if let Some(asked) = workspace
            && workspaces::find(connection, actor, asked).await?.id != workspace_id
        {
            return Err(ApiError::invalid(
                format!("The page {parent} is not in the workspace {asked}"),
                "Leave out workspace, or choose a parent in that workspace",
            ));
        }
        if named.is_some_and(|named| named.id != collection_id) {
            return Err(ApiError::invalid(
                format!("The page {parent} is not in that collection"),
                "Leave out collection, or choose a parent in that collection",
            ));
        }
        (workspace_id, Some(collection_id))
    } else if let Some(named) = named {
        if let Some(asked) = workspace
            && workspaces::find(connection, actor, asked).await?.id != named.workspace_id
        {
            return Err(ApiError::invalid(
                format!("That collection is not in the workspace {asked}"),
                "Leave out workspace, or choose a collection in that workspace",
            ));
        }
        (named.workspace_id, Some(named.id))
    } else {
        let workspace: Workspace = workspaces::for_new(connection, actor, workspace).await?;
        (workspace.id, None)
    };
    actor.require_change(Some(&workspace_id))?;
    workspaces::check_open_id(connection, organisation_id, &workspace_id).await?;
    let collection_id = match collection_id {
        Some(id) => id,
        None => collections::only(connection, actor, &workspace_id).await?,
    };
    Ok((workspace_id, collection_id))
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

/// Numbers pages from 0. A page that only shifts gets no new revision.
async fn number(
    connection: &mut PgConnection,
    organisation_id: &str,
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

/// Closes the gap that a page leaves behind.
async fn leave(
    connection: &mut PgConnection,
    organisation_id: &str,
    page: &Summary,
) -> Result<(), sqlx::Error> {
    let parent = page.parent.as_deref();
    let mut order = siblings(connection, organisation_id, &page.collection, parent).await?;
    order.retain(|id| *id != page.id);
    number(connection, organisation_id, &order).await
}

/// Fills `passages` again from the current title and text.
async fn index(
    connection: &mut PgConnection,
    organisation_id: &str,
    page: &Page,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM passages WHERE organisation_id = $1 AND page = $2")
        .bind(organisation_id)
        .bind(&page.summary.id)
        .execute(&mut *connection)
        .await?;
    let mut headings = Vec::new();
    let mut anchors = Vec::new();
    let mut heading_words = Vec::new();
    let mut texts = Vec::new();
    let mut text_words = Vec::new();
    for passage in passages::split(&page.body) {
        let mut words = passage.under.join("\n");
        if let Some(heading) = &passage.heading {
            words.push('\n');
            words.push_str(&heading.text);
        }
        heading_words.push(passages::searchable(&words));
        let (heading, anchor) = passage.heading.map(|h| (h.text, h.anchor)).unzip();
        headings.push(heading);
        anchors.push(anchor);
        text_words.push(passages::searchable(&passage.text));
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
    .bind(&page.summary.id)
    .bind(passages::searchable(&page.summary.title))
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
    page: &Page,
    why: &Why<'_>,
    changed: &[&str],
) -> Result<(), sqlx::Error> {
    let Page { summary, body } = page;
    sqlx::query(
        "INSERT INTO revisions
            (organisation_id, page, revision, action, changed, title, body, parent, position, kind,
             services, note, suggestion, restored_from, person_key, actor, at, written_in, emoji)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17,
             $18, $19)",
    )
    .bind(&actor.organisation_id)
    .bind(&summary.id)
    .bind(summary.revision)
    .bind(why.action)
    .bind(changed)
    .bind(&summary.title)
    .bind(body)
    .bind(&summary.parent)
    .bind(summary.position)
    .bind(&summary.kind)
    .bind(&summary.services)
    .bind(why.note)
    .bind(why.suggestion)
    .bind(why.restored_from)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(summary.updated_at)
    .bind(&summary.workspace_id)
    .bind(&summary.emoji)
    .execute(&mut *connection)
    .await?;
    audit::record(
        connection,
        actor,
        &format!("page.{}", why.action),
        &summary.id,
        json!({
            "revision": summary.revision,
            "changed": changed,
            "suggestion": why.suggestion,
            "restored_from": why.restored_from,
        }),
    )
    .await
}

/// The caller holds the lock of the organisation.
pub(crate) async fn create(
    connection: &mut PgConnection,
    actor: &Actor,
    new: NewPage,
) -> Result<Page, ApiError> {
    actor.require("pages:write")?;
    let organisation = &actor.organisation_id;
    let title = required("title", &new.title, MAX_TITLE)?;
    let body = edits::normalize(&new.body.unwrap_or_default());
    limited("body", &body, MAX_BODY)?;
    let emoji = emoji_of(new.emoji)?;
    let services = services_of(new.services.unwrap_or_default())?;
    let note = note_of(new.note)?;
    let asked = new.workspace.as_deref();
    let parent = new.parent.as_deref();
    let collection = new.collection.as_deref();
    let (workspace, collection) =
        place_of_new(connection, actor, asked, collection, parent).await?;
    if let Some(parent) = parent {
        check_parent(connection, organisation, &collection, None, parent).await?;
    }
    let id = id::new("pag");
    let siblings = siblings(connection, organisation, &collection, parent).await?;
    let (order, position) = tree::place(siblings, &id, new.position.map(|p| p as usize));
    let page: Page = sqlx::query_as(concat!(
        "INSERT INTO pages
            (id, organisation_id, workspace_id, title, body, parent, position, kind, services,
             created_by, created_actor, created_at, updated_by, updated_actor, updated_at,
             collection_id, emoji)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $10, $11, $12, $13, $14)
         RETURNING body, ",
        summary_columns!()
    ))
    .bind(&id)
    .bind(organisation)
    .bind(&workspace)
    .bind(&title)
    .bind(&body)
    .bind(&new.parent)
    .bind(position as i32)
    .bind(new.kind.unwrap_or(Kind::Page).as_str())
    .bind(&services)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .bind(&collection)
    .bind(&emoji)
    .fetch_one(&mut *connection)
    .await?;
    number(connection, organisation, &order).await?;
    index(connection, organisation, &page).await?;
    let why = Why::new("created", note.as_deref());
    remember(connection, actor, &page, &why, &[]).await?;
    Ok(page)
}

/// Saves what differs from `old` as one new revision. Without a difference there
/// is none. The caller holds the lock of the organisation, has checked who may do
/// this, and has made room at the new place.
pub(crate) async fn save(
    connection: &mut PgConnection,
    actor: &Actor,
    old: &Page,
    new: Page,
    why: Why<'_>,
) -> Result<Page, ApiError> {
    let (was, is) = (&old.summary, &new.summary);
    let changed: Vec<&str> = [
        ("workspace", was.workspace_id != is.workspace_id),
        ("collection", was.collection != is.collection),
        ("title", was.title != is.title),
        ("emoji", was.emoji != is.emoji),
        ("body", old.body != new.body),
        ("parent", was.parent != is.parent),
        ("position", was.position != is.position),
        ("kind", was.kind != is.kind),
        ("services", was.services != is.services),
        ("archived_at", was.archived_at != is.archived_at),
    ]
    .into_iter()
    .filter_map(|(name, differs)| differs.then_some(name))
    .collect();
    if changed.is_empty() {
        return Ok(new);
    }
    let page: Page = sqlx::query_as(concat!(
        "UPDATE pages SET title = $3, body = $4, parent = $5, position = $6, kind = $7,
             services = $8, archived_at = $9, updated_by = $10, updated_actor = $11,
             updated_at = $12, workspace_id = $13, collection_id = $14, emoji = $15,
             revision = revision + 1
         WHERE organisation_id = $1 AND id = $2
         RETURNING body, ",
        summary_columns!()
    ))
    .bind(&actor.organisation_id)
    .bind(&was.id)
    .bind(&is.title)
    .bind(&new.body)
    .bind(&is.parent)
    .bind(is.position)
    .bind(&is.kind)
    .bind(&is.services)
    .bind(is.archived_at)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .bind(&is.workspace_id)
    .bind(&is.collection)
    .bind(&is.emoji)
    .fetch_one(&mut *connection)
    .await?;
    if changed.contains(&"title") || changed.contains(&"body") {
        index(connection, &actor.organisation_id, &page).await?;
    }
    remember(connection, actor, &page, &why, &changed).await?;
    Ok(page)
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let page = read(&mut connection, &actor, &id).await?;
    Ok((revision_etag(page.summary.revision), Json(Full::from(page))))
}

pub async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(new): Body<NewPage>,
) -> Result<impl IntoResponse, ApiError> {
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let page = create(&mut transaction, &actor, new).await?;
    transaction.commit().await?;
    let etag = revision_etag(page.summary.revision);
    Ok((StatusCode::CREATED, etag, Json(Full::from(page))))
}

/// All of it as one revision, or nothing.
pub async fn patch(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    headers: HeaderMap,
    Body(changes): Body<Changes>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("pages:write")?;
    let edits = edits_of(changes.edits)?;
    let note = note_of(changes.note)?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let old = read(&mut transaction, &actor, &id).await?;
    check_editor(&mut transaction, &actor, &old).await?;
    require_if_match(&headers)?;
    check_not_archived(&old)?;
    check_revision(&headers, old.summary.revision)?;
    let mut new = old.clone();
    new.body = apply_edits("edit_does_not_apply", &id, &old.body, &edits)?;
    if let Some(title) = changes.title {
        new.summary.title = required("title", &not_null("title", title)?, MAX_TITLE)?;
    }
    if let Some(emoji) = changes.emoji {
        new.summary.emoji = emoji_of(emoji)?;
    }
    if let Some(kind) = changes.kind {
        new.summary.kind = not_null("kind", kind)?.as_str().to_owned();
    }
    if let Some(services) = changes.services {
        new.summary.services = services_of(services.unwrap_or_default())?;
    }
    let position = match changes.position {
        Some(position) => Some(not_null("position", position)? as usize),
        None => None,
    };
    let mut workspace = old.summary.workspace_id.clone();
    let mut collection = old.summary.collection.clone();
    let asked = changes
        .workspace
        .map(|asked| not_null("workspace", asked))
        .transpose()?;
    let named = match changes.collection {
        Some(id) => {
            let id = not_null("collection", id)?;
            Some(collections::find(&mut transaction, &actor, &id).await?)
        }
        None => None,
    };
    // A collection says which workspace it is in.
    let asked = match (asked, &named) {
        (Some(asked), Some(named)) if asked != named.workspace => {
            return Err(ApiError::invalid(
                format!("That collection is not in the workspace {asked}"),
                "Leave out workspace, or choose a collection in that workspace",
            ));
        }
        (asked, named) => named.as_ref().map(|one| one.workspace.clone()).or(asked),
    };
    if let Some(asked) = asked {
        let moved = workspaces::move_to(&mut transaction, &actor, &workspace, &asked).await?;
        if let Some(moved) = moved {
            workspace = moved.id;
        }
    }
    if let Some(named) = named {
        collection = named.id;
    } else if workspace != old.summary.workspace_id {
        collection =
            collections::counterpart(&mut transaction, &actor, &collection, &workspace).await?;
    }
    let elsewhere = collection != old.summary.collection;
    // In another collection the old parent is not there, so the page goes to the top.
    let kept = if elsewhere {
        None
    } else {
        old.summary.parent.clone()
    };
    let parent = changes.parent.unwrap_or(kept);
    let moves = elsewhere || parent != old.summary.parent;
    if moves {
        if let Some(parent) = &parent {
            check_parent(
                &mut transaction,
                organisation,
                &collection,
                Some(&id),
                parent,
            )
            .await?;
        }
        leave(&mut transaction, organisation, &old.summary).await?;
    }
    if moves || position.is_some() {
        let parent_id = parent.as_deref();
        let siblings = siblings(&mut transaction, organisation, &collection, parent_id).await?;
        let (order, position) = tree::place(siblings, &id, position);
        number(&mut transaction, organisation, &order).await?;
        new.summary.parent = parent;
        new.summary.position = position as i32;
        new.summary.workspace_id = workspace.clone();
        new.summary.collection = collection.clone();
    }
    let why = Why::new("changed", note.as_deref());
    let page = save(&mut transaction, &actor, &old, new, why).await?;
    if elsewhere {
        let to = (workspace.as_str(), collection.as_str());
        move_under(&mut transaction, &actor, &id, to, note.as_deref()).await?;
    }
    transaction.commit().await?;
    Ok((revision_etag(page.summary.revision), Json(Full::from(page))))
}

/// Takes everything under a page along to its collection, also the archived pages.
/// Each of them gets a revision. The caller holds the lock of the organisation.
async fn move_under(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
    (workspace_id, collection): (&str, &str),
    note: Option<&str>,
) -> Result<(), ApiError> {
    let under: Vec<String> = sqlx::query_scalar(
        "WITH RECURSIVE under AS (
             SELECT id FROM pages WHERE organisation_id = $1 AND parent = $2
             UNION
             SELECT p.id FROM pages p JOIN under u ON p.parent = u.id
             WHERE p.organisation_id = $1)
         SELECT id FROM under ORDER BY id",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    for id in under {
        let old = load(connection, &actor.organisation_id, &id).await?;
        let mut new = old.clone();
        new.summary.workspace_id = workspace_id.to_owned();
        new.summary.collection = collection.to_owned();
        save(connection, actor, &old, new, Why::new("changed", note)).await?;
    }
    Ok(())
}

/// Hides a page from the tree, search and runbooks. Nothing is lost.
pub async fn archive(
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
    actor.require_change(Some(&old.summary.workspace_id))?;
    check_revision(&headers, old.summary.revision)?;
    let mut new = old.clone();
    if old.summary.archived_at.is_none() {
        let collection = &old.summary.collection;
        let under = siblings(&mut transaction, organisation, collection, Some(&id)).await?;
        if !under.is_empty() {
            return Err(ApiError::conflict(
                "page_has_children",
                format!("There are {} pages under this one", under.len()),
                "Move or archive those first, so that none of them disappears unnoticed",
            ));
        }
        leave(&mut transaction, organisation, &old.summary).await?;
        new.summary.archived_at = Some(Utc::now());
    }
    let why = Why::new("archived", None);
    let page = save(&mut transaction, &actor, &old, new, why).await?;
    transaction.commit().await?;
    Ok((revision_etag(page.summary.revision), Json(Full::from(page))))
}

/// Brings a page back as the last one under its old parent, or at the top of the
/// workspace when that parent is archived.
pub async fn unarchive(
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
    actor.require_change(Some(&old.summary.workspace_id))?;
    check_revision(&headers, old.summary.revision)?;
    let mut new = old.clone();
    if old.summary.archived_at.is_some() {
        let collection = &old.summary.collection;
        if let Some(parent) = &old.summary.parent
            && check_parent(&mut transaction, organisation, collection, None, parent)
                .await
                .is_err_and(|error| error.status.is_client_error())
        {
            new.summary.parent = None;
        }
        let parent = new.summary.parent.as_deref();
        let siblings = siblings(&mut transaction, organisation, collection, parent).await?;
        new.summary.position = tree::place(siblings, &id, None).1 as i32;
        new.summary.archived_at = None;
    }
    let why = Why::new("unarchived", None);
    let page = save(&mut transaction, &actor, &old, new, why).await?;
    transaction.commit().await?;
    Ok((revision_etag(page.summary.revision), Json(Full::from(page))))
}

/// Until approvals exist, an agent cannot make a page disappear, also not where
/// it may edit.
fn archiver(actor: &Actor) -> Result<(), ApiError> {
    actor.require("pages:write")?;
    actor.refuse_agent()?;
    actor.person()?;
    Ok(())
}

#[derive(Deserialize, Default)]
pub struct Filter {
    /// The key of a workspace.
    pub workspace: Option<String>,
    /// The id of a collection.
    pub collection: Option<String>,
    pub kind: Option<Kind>,
    pub service: Option<String>,
    /// `true` for only the archived pages. Otherwise only the others.
    pub archived: Option<bool>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

/// Newest first, in the order they were made.
async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<List<Summary>, ApiError> {
    actor.require("pages:read")?;
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    if let Some(id) = &filter.collection {
        collections::find(&mut connection, actor, id).await?;
    }
    let pages: Vec<Summary> = sqlx::query_as(concat!(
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
    .bind(workspace)
    .bind(filter.kind.map(Kind::as_str))
    .bind(filter.service)
    .bind(filter.archived.unwrap_or(false))
    .bind(cursor(filter.cursor.as_deref())?)
    .bind(limit + 1)
    .bind(actor.readable())
    .bind(filter.collection)
    .fetch_all(&mut *connection)
    .await?;
    Ok(cut(pages, limit, |page| page.seq.to_string()))
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<List<Summary>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

pub(crate) async fn find_runbooks(
    pool: &PgPool,
    actor: &Actor,
    service: String,
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
) -> Result<List<Summary>, ApiError> {
    actor.require("pages:read")?;
    check_key("service", &service)?;
    let filter = Filter {
        kind: Some(Kind::Runbook),
        service: Some(service),
        workspace,
        limit,
        cursor,
        ..Filter::default()
    };
    find(pool, actor, filter).await
}

#[derive(Deserialize)]
pub struct RunbookQuery {
    service: String,
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

pub async fn runbooks(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<RunbookQuery>,
) -> Result<Json<List<Summary>>, ApiError> {
    let RunbookQuery {
        service,
        workspace,
        limit,
        cursor,
    } = query;
    find_runbooks(&pool, &actor, service, workspace, limit, cursor)
        .await
        .map(Json)
}
