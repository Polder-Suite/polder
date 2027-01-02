//! Lists services: `GET /v1/services` and the tool `find_service`.

use crate::shared::{Page, limit};
use axum::{Json, extract::State};
use polder_core::{
    auth::Actor,
    domain::Key,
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
    /// The key of a workspace.
    workspace: Option<String>,
    owner: Option<String>,
    q: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Service {
    key: Key,
    /// The key of its workspace.
    workspace: String,
    name: String,
    description: Option<String>,
    owner: Option<Key>,
    /// Every source that knew this service stopped seeing it.
    missing: bool,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Service>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "find_service",
        description: "Which service is this, and who owns it?",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": text("The key of a workspace. Leave it out for all of them."),
                "q": text("Part of the key, name or description"),
                "owner": text("The key of a team"),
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

async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Service>, ApiError> {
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
    Ok(Page::new(found, limit, |service| service.key.to_string()))
}

/// By key, only what the actor can see, and without retired services.
async fn select(
    connection: &mut PgConnection,
    actor: &Actor,
    filter: &Filter,
    workspace_id: Option<&str>,
    limit: i64,
) -> Result<Vec<Service>, sqlx::Error> {
    sqlx::query_as(
        "SELECT key, workspace, name, description, owner, missing FROM item_view
         WHERE organisation_id = $1 AND kind = 'service' AND lifecycle <> 'retired'
           AND ($2::text IS NULL OR owner = $2)
           AND ($3::text IS NULL
                OR position(lower($3) IN lower(concat_ws(' ', key, name, description))) > 0)
           AND ($4::text IS NULL OR key > $4)
           AND ($6::text IS NULL OR workspace_id = $6)
           AND ($7::text[] IS NULL OR workspace_id = ANY($7))
         ORDER BY key LIMIT $5",
    )
    .bind(&actor.organisation_id)
    .bind(&filter.owner)
    .bind(&filter.q)
    .bind(&filter.cursor)
    .bind(limit)
    .bind(workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// A source may have written the name and the description.
fn mark_outside(service: Service) -> Value {
    json!({
        "key": service.key,
        "workspace": service.workspace,
        "owner": service.owner,
        "missing": service.missing,
        "outside_content": { "name": service.name, "description": service.description },
    })
}

/// An argument that is text.
fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
