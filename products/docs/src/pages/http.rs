//! The routes for pages.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, HeaderName, StatusCode, header},
    response::IntoResponse,
};
use chrono::Utc;
use polder_core::{
    auth::Actor,
    domain::Key,
    error::ApiError,
    http::{Body, Query},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{
    actions::{
        check_editor, check_not_archived, check_parent, create, destination, leave, move_under,
        put, save,
    },
    domain::{Draft, Kind, Services, body_of, title_of},
    edits::{Edit, Edits, apply_to_page},
    emoji::Emoji,
    store::{self, Page, Summary, Wanted},
    tree,
};
use crate::{
    collections,
    revisions::Action,
    search::passages::{self, Passage},
    shared::{List, cursor, cut, limit_of, lock_organisation, not_null, note_of, nullable},
};

pub(crate) fn revision_etag(revision: i32) -> [(HeaderName, String); 1] {
    [(header::ETAG, format!("\"rev-{revision}\""))]
}

/// Checks `If-Match` against the current revision when it is sent.
pub(crate) fn check_revision(headers: &HeaderMap, revision: i32) -> Result<(), ApiError> {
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

fn require_if_match(headers: &HeaderMap) -> Result<(), ApiError> {
    if headers.contains_key(header::IF_MATCH) {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::PRECONDITION_REQUIRED,
        "if_match_required",
        "A change to a page needs the revision it is based on",
        "Read the page and send its ETag as If-Match, for example If-Match: \"rev-41\"",
    ))
}

/// A heading that a link can point to.
#[derive(Serialize)]
pub(crate) struct Section {
    pub heading: String,
    pub level: u8,
    pub anchor: String,
}

/// A page with its headings, so that the screens use the same anchors.
#[derive(Serialize)]
pub(crate) struct Full {
    #[serde(flatten)]
    pub page: Page,
    pub sections: Vec<Section>,
}

impl From<Page> for Full {
    fn from(page: Page) -> Self {
        let sections = sections(&passages::split(page.body.as_str()));
        Self { page, sections }
    }
}

pub(super) fn sections(passages: &[Passage]) -> Vec<Section> {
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
pub(super) struct NewPage {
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

/// Where a new page was asked to go.
pub(super) struct AskedPlace {
    /// The key of a workspace.
    pub workspace: Option<String>,
    /// The id of a collection.
    pub collection: Option<String>,
    pub parent: Option<String>,
    pub position: Option<u32>,
}

impl NewPage {
    pub fn checked(self) -> Result<(Draft, AskedPlace), ApiError> {
        let draft = Draft {
            title: title_of(&self.title)?,
            body: body_of(&self.body.unwrap_or_default())?,
            emoji: Emoji::parse_optional(self.emoji.as_deref())?,
            kind: self.kind.unwrap_or(Kind::Page),
            services: Services::parse(&self.services.unwrap_or_default())?,
            note: note_of(self.note.as_deref())?,
        };
        let place = AskedPlace {
            workspace: self.workspace,
            collection: self.collection,
            parent: self.parent,
            position: self.position,
        };
        Ok((draft, place))
    }
}

/// Only what is sent changes.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Changes {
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

/// The answer for one page.
fn answer(page: Page) -> impl IntoResponse {
    (revision_etag(page.summary.revision), Json(Full::from(page)))
}

pub(super) async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    Ok(answer(store::read(&mut connection, &actor, &id).await?))
}

pub(super) async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(new): Body<NewPage>,
) -> Result<impl IntoResponse, ApiError> {
    let page = create(&pool, &actor, new).await?;
    Ok((StatusCode::CREATED, answer(page)))
}

/// All of it as one revision, or nothing.
pub(super) async fn patch(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    headers: HeaderMap,
    Body(changes): Body<Changes>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("pages:write")?;
    let edits = Edits::parse(changes.edits)?;
    let note = note_of(changes.note.as_deref())?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let old = store::read(&mut transaction, &actor, &id).await?;
    let from = check_editor(&mut transaction, &actor, &old).await?;
    require_if_match(&headers)?;
    check_not_archived(&old)?;
    check_revision(&headers, old.summary.revision)?;
    let mut new = old.clone();
    new.body = apply_to_page("edit_does_not_apply", &id, &old.body, edits.as_slice())?;
    if let Some(title) = changes.title {
        new.summary.title = title_of(&not_null("title", title)?)?;
    }
    if let Some(emoji) = changes.emoji {
        new.summary.emoji = Emoji::parse_optional(emoji.as_deref())?;
    }
    if let Some(kind) = changes.kind {
        new.summary.kind = not_null("kind", kind)?;
    }
    if let Some(services) = changes.services {
        new.summary.services = Services::parse(&services.unwrap_or_default())?;
    }
    let position = match changes.position {
        Some(position) => Some(not_null("position", position)? as usize),
        None => None,
    };
    let (workspace, collection) = (changes.workspace, changes.collection);
    let to = destination(
        &mut transaction,
        &actor,
        &old.summary,
        &from,
        workspace,
        collection,
    )
    .await?;
    let parent = changes.parent;
    put(
        &mut transaction,
        organisation,
        &from,
        &to,
        &mut new,
        parent,
        position,
    )
    .await?;
    let (action, note) = (Action::Changed, note.as_ref());
    let page = save(
        &mut transaction,
        &actor,
        &to.workspace,
        &old,
        new,
        action,
        note,
    )
    .await?;
    if to.collection != old.summary.collection {
        move_under(&mut transaction, &actor, &id, &to, note).await?;
    }
    transaction.commit().await?;
    Ok(answer(page))
}

/// Hides a page from the tree, search and runbooks. Nothing is lost.
pub(super) async fn archive(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    archiver(&actor)?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let old = store::read(&mut transaction, &actor, &id).await?;
    let workspace = actor.changeable_workspace(Some(&old.summary.workspace_id))?;
    check_revision(&headers, old.summary.revision)?;
    let mut new = old.clone();
    if old.summary.archived_at.is_none() {
        let collection = &old.summary.collection;
        let under = store::siblings(&mut transaction, organisation, collection, Some(&id)).await?;
        if !under.is_empty() {
            return Err(ApiError::conflict(
                "page_has_children",
                format!("There are {} pages under this one", under.len()),
                "Move or archive those first, so that none of them disappears unnoticed",
            ));
        }
        leave(&mut transaction, organisation, &workspace, &old.summary).await?;
        new.summary.archived_at = Some(Utc::now());
    }
    let action = Action::Archived;
    let page = save(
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
    Ok(answer(page))
}

/// Brings a page back as the last one under its old parent, or at the top of the
/// workspace when that parent is archived.
pub(super) async fn unarchive(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    archiver(&actor)?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let old = store::read(&mut transaction, &actor, &id).await?;
    let workspace = actor.changeable_workspace(Some(&old.summary.workspace_id))?;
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
        let siblings = store::siblings(&mut transaction, organisation, collection, parent).await?;
        new.summary.position = tree::place(siblings, &id, None).1 as i32;
        new.summary.archived_at = None;
    }
    let action = Action::Unarchived;
    let page = save(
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
    Ok(answer(page))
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
pub(super) struct Filter {
    /// The key of a workspace.
    workspace: Option<String>,
    /// The id of a collection.
    collection: Option<String>,
    kind: Option<Kind>,
    service: Option<String>,
    /// `true` for only the archived pages. Otherwise only the others.
    archived: Option<bool>,
    limit: Option<i64>,
    cursor: Option<String>,
}

/// Newest first, in the order they were made.
async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<List<Summary>, ApiError> {
    actor.require("pages:read")?;
    let limit = limit_of(filter.limit);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace_id = workspaces::filter(&mut connection, actor, asked).await?;
    if let Some(id) = &filter.collection {
        collections::find(&mut connection, actor, id).await?;
    }
    let wanted = Wanted {
        workspace_id,
        collection: filter.collection,
        kind: filter.kind,
        service: filter.service,
        archived: filter.archived.unwrap_or(false),
        before: cursor(filter.cursor.as_deref())?,
        limit: limit + 1,
    };
    let pages = store::list(&mut connection, actor, wanted).await?;
    Ok(cut(pages, limit, |page| page.seq.to_string()))
}

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<List<Summary>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

#[derive(Deserialize)]
pub(super) struct RunbookQuery {
    pub service: String,
    pub workspace: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

/// For the API and for the tool.
pub(super) async fn find_runbooks(
    pool: &PgPool,
    actor: &Actor,
    query: RunbookQuery,
) -> Result<List<Summary>, ApiError> {
    actor.require("pages:read")?;
    let service = Key::parse("service", &query.service)?;
    let filter = Filter {
        kind: Some(Kind::Runbook),
        service: Some(service.into_string()),
        workspace: query.workspace,
        limit: query.limit,
        cursor: query.cursor,
        ..Filter::default()
    };
    find(pool, actor, filter).await
}

pub(super) async fn runbooks(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<RunbookQuery>,
) -> Result<Json<List<Summary>>, ApiError> {
    find_runbooks(&pool, &actor, query).await.map(Json)
}

#[derive(Deserialize)]
pub(super) struct TreeQuery {
    workspace: Option<String>,
    /// The id of a collection.
    collection: Option<String>,
}

/// Every page at once, without archived pages: of one workspace, or of all of them,
/// workspace after workspace and collection after collection.
pub(super) async fn tree(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<TreeQuery>,
) -> Result<Json<Value>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, &actor, asked).await?;
    if let Some(id) = &query.collection {
        collections::find(&mut connection, &actor, id).await?;
    }
    let (workspace, collection) = (workspace.as_deref(), query.collection.as_deref());
    let pages = store::tree(&mut connection, &actor, workspace, collection).await?;
    let pages = pages
        .into_iter()
        .map(|page| (page.id.clone(), page.parent.clone(), page))
        .collect();
    Ok(Json(json!({ "items": tree::nest(pages) })))
}
