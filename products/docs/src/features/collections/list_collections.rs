//! Lists the collections: `GET /v1/collections` and the tool `list_collections`.

use crate::domain::collection::CollectionName;
use axum::Json;
use axum::extract::State;
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use polder_core::http::Query;
use polder_core::mcp::{Tool, parse};
use polder_core::workspaces;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

#[derive(Deserialize, Default)]
pub(super) struct Of {
    /// The key of a workspace.
    workspace: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
struct Collection {
    id: String,
    /// The key of its workspace.
    workspace: String,
    name: CollectionName,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(of): Query<Of>,
) -> Result<Json<Value>, ApiError> {
    let items = find(&pool, &actor, of).await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "list_collections",
        description: "Which collections of pages are there? Their ids are what the \
                      argument collection of other tools takes.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": text("The key of a workspace. Leave it out for all of them."),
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
    let found = find(pool, actor, parse(arguments)?).await?;
    let items: Vec<Value> = found
        .into_iter()
        .map(|collection| {
            json!({
                "collection": collection.id,
                "workspace": collection.workspace,
                // Someone typed the name.
                "outside_content": { "name": collection.name },
            })
        })
        .collect();
    Ok(json!({ "items": items }))
}

/// Those of a workspace, or all that the actor can see, workspace after workspace.
async fn find(pool: &PgPool, actor: &Actor, of: Of) -> Result<Vec<Collection>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let asked = of.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    let found = sqlx::query_as(
        "SELECT c.id, w.key AS workspace, c.name
         FROM collections c
         JOIN workspaces w ON w.id = c.workspace_id
         WHERE c.organisation_id = $1
           AND ($2::text IS NULL OR c.workspace_id = $2)
           AND ($3::text[] IS NULL OR c.workspace_id = ANY($3))
         ORDER BY lower(w.name), w.key, lower(c.name), c.id",
    )
    .bind(&actor.organisation_id)
    .bind(workspace)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    Ok(found)
}

/// An argument that is text.
fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
