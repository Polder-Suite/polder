//! Changes a page, its text or its place: `PATCH /v1/pages/{id}`. All of it is one
//! revision, or nothing happens.

use crate::domain::edits::{Edit, Edits, apply_to_page};
use crate::domain::emoji::Emoji;
use crate::domain::note::{Note, note_of};
use crate::domain::page::{Kind, PageBody, Services, Title, check_not_archived, title_of};
use crate::domain::passages::{Section, outline, searchable, split};
use crate::domain::tree::{Refusal, check_parent as allowed_parent, place};
use crate::shared::lock_organisation;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use polder_core::access::ChangeableWorkspace;
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use polder_core::http::Body;
use polder_core::{audit, workspaces};
use serde::{Deserialize, Deserializer, Serialize};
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
    /// Only the one that the page is in.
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

#[derive(Clone, Serialize, sqlx::FromRow)]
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
    Body(changes): Body<Changes>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("pages:write")?;
    let edits = Edits::parse(changes.edits)?;
    let note = note_of(changes.note.as_deref())?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let old = read(&mut transaction, &actor, &id).await?;
    // A person, or an agent acting for one.
    actor.person()?;
    let workspace = actor.changeable_workspace(Some(&old.workspace_id))?;
    require_if_match(&headers)?;
    check_not_archived(&old.id, old.archived_at)?;
    check_revision(&headers, old.revision)?;
    let mut new = old.clone();
    new.body = apply_to_page("edit_does_not_apply", &id, &old.body, edits.as_slice())?;
    if let Some(title) = changes.title {
        new.title = title_of(&not_null("title", title)?)?;
    }
    if let Some(emoji) = changes.emoji {
        new.emoji = Emoji::parse_optional(emoji.as_deref())?;
    }
    if let Some(kind) = changes.kind {
        new.kind = not_null("kind", kind)?;
    }
    if let Some(services) = changes.services {
        new.services = Services::parse(&services.unwrap_or_default())?;
    }
    let position = match changes.position {
        Some(position) => Some(not_null("position", position)? as usize),
        None => None,
    };
    let (asked_workspace, asked_collection) = (changes.workspace, changes.collection);
    let to = destination(
        &mut transaction,
        &actor,
        &old,
        asked_workspace,
        asked_collection,
    )
    .await?;
    let parent = changes.parent;
    relocate(
        &mut transaction,
        organisation,
        &workspace,
        &to,
        &mut new,
        parent,
        position,
    )
    .await?;
    let note = note.as_ref();
    let page = save(&mut transaction, &actor, &workspace, &old, new, note).await?;
    if to != old.collection {
        move_under(&mut transaction, &actor, &workspace, &id, &to, note).await?;
    }
    transaction.commit().await?;
    Ok(answer(page))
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

/// Saves what differs from `old` as one new revision. Without a difference there is none.
async fn save(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    old: &Page,
    new: Page,
    note: Option<&Note>,
) -> Result<Page, ApiError> {
    let changed: Vec<&str> = [
        ("collection", old.collection != new.collection),
        ("title", old.title != new.title),
        ("emoji", old.emoji != new.emoji),
        ("body", old.body != new.body),
        ("parent", old.parent != new.parent),
        ("position", old.position != new.position),
        ("kind", old.kind != new.kind),
        ("services", old.services != new.services),
    ]
    .into_iter()
    .filter_map(|(name, differs)| differs.then_some(name))
    .collect();
    if changed.is_empty() {
        return Ok(new);
    }
    let page = write(connection, actor, workspace, &new).await?;
    if changed.contains(&"title") || changed.contains(&"body") {
        index(connection, &actor.organisation_id, workspace, &page).await?;
    }
    remember(connection, actor, workspace, &page, note, &changed).await?;
    Ok(page)
}

/// The id of the collection that a change puts a page in. Often that is where it is.
/// `workspace` and `collection` are what was asked, where null is refused. Both have to be
/// of the workspace that the page is in.
async fn destination(
    connection: &mut PgConnection,
    actor: &Actor,
    page: &Page,
    workspace: Option<Option<String>>,
    collection: Option<Option<String>>,
) -> Result<String, ApiError> {
    let at = &page.workspace_id;
    if let Some(asked) = workspace {
        let asked = not_null("workspace", asked)?;
        workspaces::check_same(connection, actor, at, Some(&asked)).await?;
    }
    let Some(asked) = collection else {
        return Ok(page.collection.clone());
    };
    let asked = not_null("collection", asked)?;
    let found = find_collection(connection, actor, &asked).await?;
    workspaces::check_same(connection, actor, at, Some(&found.workspace)).await?;
    Ok(found.id)
}

/// Gives `new` its place in the collection `to`, makes room there and closes the gap that
/// it leaves. `parent` and `position` are what was asked. The caller saves the page.
async fn relocate(
    connection: &mut PgConnection,
    organisation: &str,
    workspace: &ChangeableWorkspace,
    to: &str,
    new: &mut Page,
    parent: Option<Option<String>>,
    position: Option<usize>,
) -> Result<(), ApiError> {
    let old = new.clone();
    let elsewhere = to != old.collection;
    // In another collection the old parent is not there, so the page goes to the top.
    let kept = if elsewhere { None } else { old.parent.clone() };
    let parent = parent.unwrap_or(kept);
    let moves = elsewhere || parent != old.parent;
    if moves {
        if let Some(parent) = &parent {
            let page = Some(old.id.as_str());
            check_parent(connection, organisation, to, page, parent).await?;
        }
        leave(connection, organisation, workspace, &old).await?;
    }
    if moves || position.is_some() {
        let there = siblings(connection, organisation, to, parent.as_deref()).await?;
        let (order, position) = place(there, &old.id, position);
        number(connection, organisation, workspace, &order).await?;
        new.parent = parent;
        new.position = position as i32;
        new.collection = to.to_owned();
    }
    Ok(())
}

/// Takes everything under a page along to the collection `to`, also the archived pages.
/// Each of them gets a revision. The caller holds the lock of the organisation.
async fn move_under(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    id: &str,
    to: &str,
    note: Option<&Note>,
) -> Result<(), ApiError> {
    for id in under(connection, &actor.organisation_id, id).await? {
        let old = load(connection, &actor.organisation_id, &id).await?;
        let mut new = old.clone();
        new.collection = to.to_owned();
        save(connection, actor, workspace, &old, new, note).await?;
    }
    Ok(())
}

/// The ids of everything under a page, also the archived pages.
async fn under(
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

/// The page, whoever asks. Only for what moves along with a page that was read.
async fn load(
    connection: &mut PgConnection,
    organisation_id: &str,
    id: &str,
) -> Result<Page, ApiError> {
    let page: Option<Page> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM pages WHERE organisation_id = $1 AND id = $2"
    ))
    .bind(organisation_id)
    .bind(id)
    .fetch_optional(connection)
    .await?;
    page.ok_or_else(|| unknown(id))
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

/// Saves the page as the next revision. It stays in its workspace, which this is.
async fn write(
    connection: &mut PgConnection,
    actor: &Actor,
    _: &ChangeableWorkspace,
    page: &Page,
) -> Result<Page, sqlx::Error> {
    sqlx::query_as(concat!(
        "UPDATE pages SET title = $3, body = $4, parent = $5, position = $6, kind = $7,
             services = $8, updated_by = $9, updated_actor = $10, updated_at = $11,
             collection_id = $12, emoji = $13, revision = revision + 1
         WHERE organisation_id = $1 AND id = $2
         RETURNING ",
        columns!()
    ))
    .bind(&actor.organisation_id)
    .bind(&page.id)
    .bind(&page.title)
    .bind(&page.body)
    .bind(&page.parent)
    .bind(page.position)
    .bind(page.kind.as_str())
    .bind(&page.services)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .bind(&page.collection)
    .bind(&page.emoji)
    .fetch_one(connection)
    .await
}

/// A collection that a body names.
#[derive(sqlx::FromRow)]
struct Collection {
    id: String,
    /// The key of its workspace.
    workspace: String,
}

/// The collection, if the actor may see it.
async fn find_collection(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Collection, ApiError> {
    let found: Option<Collection> = sqlx::query_as(
        "SELECT c.id, w.key AS workspace FROM collections c
         JOIN workspaces w ON w.id = c.workspace_id
         WHERE c.organisation_id = $1 AND c.id = $2
           AND ($3::text[] IS NULL OR c.workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    found.ok_or_else(|| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "unknown_collection",
            format!("There is no collection {id:?}"),
            "Look up the ids with GET /v1/collections",
        )
    })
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

/// Checks that a page can go under a parent in a collection. A new page is `None`.
async fn check_parent(
    connection: &mut PgConnection,
    organisation_id: &str,
    collection_id: &str,
    page: Option<&str>,
    parent: &str,
) -> Result<(), ApiError> {
    let parents = parents(connection, organisation_id, collection_id, page).await?;
    // A page that comes from elsewhere does not make a page there a parent.
    let there = if is_in_collection(connection, organisation_id, collection_id, parent).await? {
        Ok(())
    } else {
        Err(Refusal::UnknownParent)
    };
    allowed_parent(&parents, page, parent)
        .and(there)
        .map_err(|refusal| refusal.error(parent))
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
    note: Option<&Note>,
    changed: &[&str],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO revisions
            (organisation_id, page, revision, action, changed, title, body, parent, position, kind,
             services, note, person_key, actor, at, written_in, emoji)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
    )
    .bind(&actor.organisation_id)
    .bind(&page.id)
    .bind(page.revision)
    .bind("changed")
    .bind(changed)
    .bind(&page.title)
    .bind(&page.body)
    .bind(&page.parent)
    .bind(page.position)
    .bind(page.kind.as_str())
    .bind(&page.services)
    .bind(note)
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
        "page.changed",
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

/// For a field where leaving it out and sending null differ.
fn nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

fn not_null<T>(field: &str, value: Option<T>) -> Result<T, ApiError> {
    value.ok_or_else(|| {
        ApiError::invalid(
            format!("{field} cannot be empty"),
            format!("Send a {field}, or leave it out to keep the current one"),
        )
    })
}
