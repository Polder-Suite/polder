//! Every page that is not archived, as a tree: `GET /v1/tree`. Of one workspace or
//! collection, or of all of them, workspace after workspace and collection after
//! collection.

use crate::domain::tree::nest;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use polder_core::http::Query;
use polder_core::workspaces;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
pub(super) struct TreeQuery {
    workspace: Option<String>,
    /// The id of a collection.
    collection: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
struct TreePage {
    id: String,
    title: String,
    emoji: Option<String>,
    kind: String,
    link: String,
    workspace: String,
    collection: String,
    #[serde(skip)]
    parent: Option<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<TreeQuery>,
) -> Result<Json<Value>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, &actor, asked).await?;
    if let Some(id) = &query.collection {
        check_collection(&mut connection, &actor, id).await?;
    }
    let (workspace, collection) = (workspace.as_deref(), query.collection.as_deref());
    let pages = read(&mut connection, &actor, workspace, collection).await?;
    let pages = pages
        .into_iter()
        .map(|page| (page.id.clone(), page.parent.clone(), page))
        .collect();
    Ok(Json(json!({ "items": nest(pages) })))
}

/// In order.
async fn read(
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

/// Refuses a collection that the actor cannot see.
async fn check_collection(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<(), ApiError> {
    let found: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM collections WHERE organisation_id = $1 AND id = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3)))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_one(connection)
    .await?;
    if found {
        return Ok(());
    }
    Err(unknown_collection(id))
}

fn unknown_collection(id: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        "unknown_collection",
        format!("There is no collection {id:?}"),
        "Look up the ids with GET /v1/collections",
    )
}
