//! One page: `GET /v1/pages/{id}`, and the tool `read_page`, which can also read one
//! section.

use crate::domain::emoji::Emoji;
use crate::domain::page::{Kind, PageBody, Services, Title};
use crate::domain::passages::{Section, outline, section, sections, split};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use polder_core::mcp::{Tool, parse};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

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
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    Ok(answer(read(&mut connection, &actor, &id).await?))
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "read_page",
        description: "Read a page as Markdown, or one section with everything under it",
        input_schema: json!({
            "type": "object",
            "properties": {
                "page": text("The id of a page, such as pag_01K7"),
                "section": text("An anchor from search_docs or from the sections of the \
                                 page. Leave it out for the whole page."),
            },
            "required": ["page"],
        }),
        read_only: true,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    page: String,
    section: Option<String>,
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let asked: Read = parse(arguments)?;
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let page = read(&mut connection, actor, &asked.page).await?;
    let passages = split(page.body.as_str());
    let mut answer = marked(&page);
    let body = match &asked.section {
        None => {
            answer["outside_content"]["sections"] = json!(sections(&passages));
            page.body.as_str()
        }
        Some(anchor) => {
            answer["section"] = json!(anchor);
            section(page.body.as_str(), &passages, anchor).ok_or_else(|| {
                ApiError::not_found(
                    format!("The page {} has no section {anchor}", asked.page),
                    "Read the page without section. Its sections have the anchors.",
                )
            })?
        }
    };
    answer["outside_content"]["body"] = json!(body);
    Ok(answer)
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

/// Everything but the text. What someone typed is marked.
fn marked(page: &Page) -> Value {
    json!({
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
    })
}

/// An argument that is text.
fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
