//! Lists changes, newest first: `GET /v1/changes` and the tool `recent_changes`.

use crate::shared::{Page, limit};
use axum::{Json, extract::State};
use chrono::{DateTime, Utc};
use polder_core::{
    auth::Actor,
    error::ApiError,
    http::Query,
    mcp::{Tool, parse},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
pub(super) struct Filter {
    since: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    service: Option<String>,
    /// The key of a workspace.
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Change {
    id: String,
    /// The key of the item, which can also be of another kind.
    service: String,
    /// The key of the workspace of that item.
    workspace: String,
    at: DateTime<Utc>,
    title: String,
    version: Option<String>,
    url: Option<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Change>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

pub(crate) fn tool() -> Tool {
    let time = json!({ "type": "string", "format": "date-time" });
    Tool {
        name: "recent_changes",
        description: "What went live around this time? Newest first.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": text("The key of a workspace. Leave it out for all of them."),
                "since": time,
                "until": time,
                "service": text("Leave it out for all services"),
                "cursor": text("next_cursor of the last answer"),
            },
        }),
        read_only: true,
    }
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let page = find(pool, actor, parse(arguments)?).await?;
    Ok(json!(page.map(mark_outside)))
}

async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Change>, ApiError> {
    actor.require("services:read")?;
    let limit = limit(filter.limit);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace_id = workspaces::filter(&mut connection, actor, asked).await?;
    let found = select(
        &mut connection,
        actor,
        &filter,
        workspace_id.as_deref(),
        limit + 1,
    )
    .await?;
    Ok(Page::new(found, limit, |change| change.id.clone()))
}

/// Newest first, and only what the actor can see.
async fn select(
    connection: &mut PgConnection,
    actor: &Actor,
    filter: &Filter,
    workspace_id: Option<&str>,
    limit: i64,
) -> Result<Vec<Change>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, service, at, title, version, url,
             (SELECT w.key FROM items i JOIN workspaces w ON w.id = i.workspace_id
              WHERE i.organisation_id = changes.organisation_id AND i.key = changes.service)
                 AS workspace
         FROM changes
         WHERE organisation_id = $1 AND ($2::timestamptz IS NULL OR at >= $2)
           AND ($3::timestamptz IS NULL OR at <= $3) AND ($4::text IS NULL OR service = $4)
           AND ($5::text IS NULL OR (at, id) <
                (SELECT c.at, c.id FROM changes c
                 JOIN items i ON i.organisation_id = c.organisation_id AND i.key = c.service
                 WHERE c.organisation_id = $1 AND c.id = $5
                   AND ($8::text[] IS NULL OR i.workspace_id = ANY($8))))
           AND ($8::text[] IS NULL OR EXISTS (SELECT 1 FROM items i
                WHERE i.organisation_id = $1 AND i.key = changes.service
                  AND i.workspace_id = ANY($8)))
           AND ($7::text IS NULL OR EXISTS (SELECT 1 FROM items i
                WHERE i.organisation_id = $1 AND i.key = changes.service AND i.workspace_id = $7))
         ORDER BY at DESC, id DESC LIMIT $6",
    )
    .bind(&actor.organisation_id)
    .bind(filter.since)
    .bind(filter.until)
    .bind(&filter.service)
    .bind(&filter.cursor)
    .bind(limit)
    .bind(workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// Another system may have written the text.
fn mark_outside(change: Change) -> Value {
    json!({
        "id": change.id,
        "service": change.service,
        "workspace": change.workspace,
        "at": change.at,
        "outside_content": {
            "title": change.title,
            "version": change.version,
            "url": change.url,
        },
    })
}

/// An argument that is text.
fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
