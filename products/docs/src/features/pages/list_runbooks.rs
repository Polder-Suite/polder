//! The runbooks of a service: `GET /v1/runbooks` and the tool `find_runbook`.

use crate::domain::emoji::Emoji;
use crate::domain::page::{Kind, Services, Title};
use crate::shared::{List, cursor, cut, limit_of};
use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use polder_core::auth::Actor;
use polder_core::domain::Key;
use polder_core::error::ApiError;
use polder_core::http::Query;
use polder_core::mcp::{Tool, parse};
use polder_core::workspaces;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

#[derive(Deserialize)]
pub(super) struct RunbookQuery {
    service: String,
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Summary {
    #[serde(skip)]
    seq: i64,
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
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<RunbookQuery>,
) -> Result<Json<List<Summary>>, ApiError> {
    find(&pool, &actor, query).await.map(Json)
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "find_runbook",
        description: "What should I do when this service breaks? Read what it finds \
                      with read_page.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "service": text("The key of a service, for example checkout-api"),
                "workspace": text("The key of a workspace. Leave it out for all of \
                                   them."),
                "cursor": text("next_cursor of the last answer"),
            },
            "required": ["service"],
        }),
        read_only: true,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FindRunbook {
    service: String,
    workspace: Option<String>,
    cursor: Option<String>,
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let asked: FindRunbook = parse(arguments)?;
    let query = RunbookQuery {
        service: asked.service,
        workspace: asked.workspace,
        limit: None,
        cursor: asked.cursor,
    };
    let found = find(pool, actor, query).await?;
    let items: Vec<Value> = found.items.iter().map(marked).collect();
    Ok(json!({ "items": items, "next_cursor": found.next_cursor }))
}

/// Newest first, without archived ones.
async fn find(
    pool: &PgPool,
    actor: &Actor,
    query: RunbookQuery,
) -> Result<List<Summary>, ApiError> {
    actor.require("pages:read")?;
    let limit = limit_of(query.limit);
    let service = Key::parse("service", &query.service)?;
    let mut connection = pool.acquire().await?;
    let asked = query.workspace.as_deref();
    let workspace_id = workspaces::filter(&mut connection, actor, asked).await?;
    let before = cursor(query.cursor.as_deref())?;
    let pages: Vec<Summary> = sqlx::query_as(
        "SELECT seq, id,
             (SELECT key FROM workspaces w WHERE w.id = pages.workspace_id) AS workspace,
             collection_id AS collection,
             title, emoji, parent, position, kind, services, revision,
             created_by, created_actor, created_at, updated_by, updated_actor, updated_at,
             archived_at, '/pages/' || id AS link
         FROM pages
         WHERE organisation_id = $1
           AND kind = 'runbook' AND $4 = ANY(services) AND archived_at IS NULL
           AND ($3::text IS NULL OR workspace_id = $3)
           AND ($5::bigint IS NULL OR seq < $5)
           AND ($6::text[] IS NULL OR workspace_id = ANY($6))
         ORDER BY seq DESC LIMIT $2",
    )
    .bind(&actor.organisation_id)
    .bind(limit + 1)
    .bind(workspace_id)
    .bind(service.into_string())
    .bind(before)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    Ok(cut(pages, limit, |page| page.seq.to_string()))
}

/// Everything but the text. What someone typed is marked.
fn marked(page: &Summary) -> Value {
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
