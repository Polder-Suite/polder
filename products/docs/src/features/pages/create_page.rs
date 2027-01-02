//! Makes a page: `POST /v1/pages` and the tool `write_page`.

use crate::domain::collection::{CollectionName, first};
use crate::domain::emoji::Emoji;
use crate::domain::note::{Note, note_of};
use crate::domain::page::{Kind, PageBody, Services, Title, body_of, title_of};
use crate::domain::passages::{Section, outline, searchable, split};
use crate::domain::tree::{Refusal, check_parent as allowed_parent, place, unknown_parent};
use crate::shared::lock_organisation;
use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use polder_core::access::ChangeableWorkspace;
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use polder_core::http::Body;
use polder_core::mcp::{Tool, parse};
use polder_core::{audit, id, workspaces};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use std::collections::HashMap;

/// The columns of a page.
macro_rules! columns {
    () => {
        "id,
         (SELECT key FROM workspaces w WHERE w.id = pages.workspace_id) AS workspace,
         collection_id AS collection,
         title, emoji, parent, position, kind, services, revision,
         created_by, created_actor, created_at, updated_by, updated_actor, updated_at,
         archived_at, '/pages/' || id AS link, body"
    };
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
struct AskedPlace {
    /// The key of a workspace.
    workspace: Option<String>,
    /// The id of a collection.
    collection: Option<String>,
    parent: Option<String>,
    position: Option<u32>,
}

impl NewPage {
    fn checked(self) -> Result<(Draft, AskedPlace), ApiError> {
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

/// What someone writes of a new page, without its place.
struct Draft {
    title: Title,
    body: PageBody,
    emoji: Option<Emoji>,
    kind: Kind,
    services: Services,
    /// Why it was made.
    note: Option<Note>,
}

#[derive(Serialize, sqlx::FromRow)]
struct Page {
    id: String,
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
    Body(new): Body<NewPage>,
) -> Result<impl IntoResponse, ApiError> {
    let page = create(&pool, &actor, new).await?;
    Ok((StatusCode::CREATED, answer(page)))
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "write_page",
        description: "Create a new page. Use search_docs first: when there is one \
                      already, use suggest_edit on it.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": text("The key of a workspace. Needed without a parent when \n                                           there is more than one."),
                "title": text("At most 200 characters"),
                "emoji": text("One emoji shown in front of the title"),
                "body": text("Markdown, without the title"),
                "collection": text("The id of a collection, from list_collections. \
                                    Needed without a parent when the workspace has \
                                    more than one."),
                "parent": text("The id of the page it goes under, in the same collection"),
                "position": { "type": "integer", "minimum": 0,
                    "description": "Its place under the parent. Left out is last." },
                "kind": { "type": "string", "enum": ["page", "runbook"] },
                "services": { "type": "array", "items": { "type": "string" },
                    "description": "Keys of the services it is about" },
                "note": text("Why you made it, at most 500 characters"),
            },
            "required": ["title"],
        }),
        read_only: false,
    }
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let page = create(pool, actor, parse(arguments)?).await?;
    // What someone typed is marked.
    Ok(json!({
        "page": page.id,
        "workspace": page.workspace,
        "collection": page.collection,
        "parent": page.parent,
        "kind": page.kind,
        "services": page.services,
        "revision": page.revision,
        "updated_by": page.updated_by,
        "updated_actor": page.updated_actor,
        "updated_at": page.updated_at,
        "archived_at": page.archived_at,
        "link": page.link,
        "outside_content": { "title": page.title, "emoji": page.emoji },
    }))
}

async fn create(pool: &PgPool, actor: &Actor, new: NewPage) -> Result<Page, ApiError> {
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    actor.require("pages:write")?;
    let (draft, asked) = new.checked()?;
    let parent = asked.parent.as_deref();
    let (workspace, collection) = place_of_new(
        &mut transaction,
        actor,
        asked.workspace.as_deref(),
        asked.collection.as_deref(),
        parent,
    )
    .await?;
    if let Some(parent) = parent {
        check_parent(&mut transaction, organisation, &collection, None, parent).await?;
    }
    let id = id::new("pag");
    let siblings = siblings(&mut transaction, organisation, &collection, parent).await?;
    let (order, position) = place(siblings, &id, asked.position.map(|p| p as usize));
    let at = Place {
        collection,
        parent: asked.parent,
        position,
    };
    let page = insert(&mut transaction, actor, &workspace, &id, &draft, &at).await?;
    number(&mut transaction, organisation, &workspace, &order).await?;
    index(&mut transaction, organisation, &workspace, &page).await?;
    let note = draft.note.as_ref();
    remember(&mut transaction, actor, &workspace, &page, note, &[]).await?;
    transaction.commit().await?;
    Ok(page)
}

/// Where a page is in its workspace.
struct Place {
    /// The id of its collection.
    collection: String,
    parent: Option<String>,
    /// Among the pages with the same parent, from 0.
    position: usize,
}

/// The workspace and the id of the collection of a new page: those of its parent, or
/// else the ones for something new. The caller holds the lock of the organisation.
async fn place_of_new(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: Option<&str>,
    collection: Option<&str>,
    parent: Option<&str>,
) -> Result<(ChangeableWorkspace, String), ApiError> {
    let organisation_id = &actor.organisation_id;
    let named = match collection {
        Some(id) => Some(find_collection(connection, actor, id).await?),
        None => None,
    };
    let (workspace_id, collection_id) = if let Some(parent) = parent {
        let (workspace_id, collection_id) = place_of(connection, organisation_id, parent)
            .await?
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
            return Err(not_in_workspace(asked));
        }
        (named.workspace_id, Some(named.id))
    } else {
        let workspace = workspaces::for_new(connection, actor, workspace).await?;
        (workspace.id, None)
    };
    let changeable = actor.changeable_workspace(Some(&workspace_id))?;
    workspaces::check_open_id(connection, organisation_id, &workspace_id).await?;
    let collection_id = match collection_id {
        Some(id) => id,
        None => only_collection(connection, actor, &changeable).await?,
    };
    Ok((changeable, collection_id))
}

fn not_in_workspace(asked: &str) -> ApiError {
    ApiError::invalid(
        format!("That collection is not in the workspace {asked}"),
        "Leave out workspace, or choose a collection in that workspace",
    )
}

async fn insert(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    id: &str,
    draft: &Draft,
    at: &Place,
) -> Result<Page, sqlx::Error> {
    sqlx::query_as(concat!(
        "INSERT INTO pages
            (id, organisation_id, workspace_id, title, body, parent, position, kind, services,
             created_by, created_actor, created_at, updated_by, updated_actor, updated_at,
             collection_id, emoji)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $10, $11, $12, $13, $14)
         RETURNING ",
        columns!()
    ))
    .bind(id)
    .bind(&actor.organisation_id)
    .bind(workspace.id())
    .bind(&draft.title)
    .bind(&draft.body)
    .bind(&at.parent)
    .bind(at.position as i32)
    .bind(draft.kind.as_str())
    .bind(&draft.services)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .bind(&at.collection)
    .bind(&draft.emoji)
    .fetch_one(connection)
    .await
}

/// The ids of the workspace and the collection of a page, whoever asks.
async fn place_of(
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

/// A collection that a body names.
#[derive(sqlx::FromRow)]
struct Collection {
    id: String,
    workspace_id: String,
}

/// The collection, if the actor may see it.
async fn find_collection(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Collection, ApiError> {
    let found: Option<Collection> = sqlx::query_as(
        "SELECT c.id, c.workspace_id FROM collections c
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

/// The id of the only collection of a workspace, which is made when there is none yet.
/// With more than one it must be said which. The caller holds the lock of the
/// organisation.
async fn only_collection(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
) -> Result<String, ApiError> {
    let mut found: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM collections WHERE organisation_id = $1 AND workspace_id = $2
         ORDER BY lower(name), id",
    )
    .bind(&actor.organisation_id)
    .bind(workspace.id())
    .fetch_all(&mut *connection)
    .await?;
    if found.len() > 1 {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "collection_required",
            format!("Say which collection this is for: {}", found.join(", ")),
            "Send collection with one of these ids. GET /v1/collections has their names.",
        ));
    }
    match found.pop() {
        Some(id) => Ok(id),
        None => Ok(insert_collection(connection, actor, workspace, &first()?).await?),
    }
}

/// Returns the id.
async fn insert_collection(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    name: &CollectionName,
) -> Result<String, sqlx::Error> {
    let id = id::new("col");
    sqlx::query(
        "INSERT INTO collections (id, organisation_id, workspace_id, name, created_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&id)
    .bind(&actor.organisation_id)
    .bind(workspace.id())
    .bind(name)
    .bind(Utc::now())
    .execute(&mut *connection)
    .await?;
    let details = json!({ "name": name });
    audit::record(connection, actor, "collection.created", &id, details).await?;
    Ok(id)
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
    .bind("created")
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
        "page.created",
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

/// An argument that is text.
fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
