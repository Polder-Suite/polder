//! What Docs keeps about a workspace, and how its pages hang together.

use axum::{
    Json,
    extract::{Path, State},
};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query},
    workspaces::{self, Workspace},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{collections, lock_organisation};
use crate::tree;

#[derive(Serialize)]
pub struct Settings {
    pub workspace: String,
    pub agents_edit_directly: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSettings {
    agents_edit_directly: bool,
}

pub(crate) async fn agents_edit_directly(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace_id: &str,
) -> Result<bool, sqlx::Error> {
    let direct: Option<bool> = sqlx::query_scalar(
        "SELECT agents_edit_directly FROM workspace_settings
         WHERE organisation_id = $1 AND workspace_id = $2",
    )
    .bind(organisation_id)
    .bind(workspace_id)
    .fetch_optional(connection)
    .await?;
    Ok(direct.unwrap_or(false))
}

/// The workspace in a path.
async fn found(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Workspace, ApiError> {
    workspaces::find(connection, actor, key)
        .await
        .map_err(|error| {
            if error.code == "unknown_workspace" {
                ApiError::not_found(error.title, error.fix)
            } else {
                error
            }
        })
}

pub async fn get_settings(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Settings>, ApiError> {
    actor.require("spaces:read")?;
    let mut connection = pool.acquire().await?;
    let organisation = &actor.organisation_id;
    let workspace = found(&mut connection, &actor, &key).await?;
    let agents_edit_directly =
        agents_edit_directly(&mut connection, organisation, &workspace.id).await?;
    Ok(Json(Settings {
        workspace: workspace.key,
        agents_edit_directly,
    }))
}

pub async fn put_settings(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewSettings>,
) -> Result<Json<Settings>, ApiError> {
    actor.require("spaces:write")?;
    // This decides what agents may do.
    actor.refuse_agent()?;
    actor.person()?;
    let mut transaction = pool.begin().await?;
    let organisation = &actor.organisation_id;
    lock_organisation(&mut transaction, organisation).await?;
    let workspace = found(&mut transaction, &actor, &key).await?;
    actor.require_change(Some(&workspace.id))?;
    sqlx::query(
        "INSERT INTO workspace_settings (organisation_id, workspace_id, agents_edit_directly)
         VALUES ($1, $2, $3)
         ON CONFLICT (organisation_id, workspace_id)
         DO UPDATE SET agents_edit_directly = excluded.agents_edit_directly",
    )
    .bind(organisation)
    .bind(&workspace.id)
    .bind(new.agents_edit_directly)
    .execute(&mut *transaction)
    .await?;
    let details = json!({ "agents_edit_directly": new.agents_edit_directly });
    audit::record(
        &mut transaction,
        &actor,
        "workspace.settings",
        &key,
        details,
    )
    .await?;
    transaction.commit().await?;
    Ok(Json(Settings {
        workspace: workspace.key,
        agents_edit_directly: new.agents_edit_directly,
    }))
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

#[derive(Deserialize)]
pub struct TreeQuery {
    workspace: Option<String>,
    /// The id of a collection.
    collection: Option<String>,
}

/// Every page at once, without archived pages: of one workspace, or of all of them,
/// workspace after workspace and collection after collection.
pub async fn tree(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<TreeQuery>,
) -> Result<Json<Value>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let organisation = &actor.organisation_id;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, &actor, asked).await?;
    if let Some(id) = &query.collection {
        collections::find(&mut connection, &actor, id).await?;
    }
    let pages: Vec<TreePage> = sqlx::query_as(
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
    .bind(organisation)
    .bind(workspace)
    .bind(actor.readable())
    .bind(query.collection)
    .fetch_all(&mut *connection)
    .await?;
    let pages = pages
        .into_iter()
        .map(|page| (page.id.clone(), page.parent.clone(), page))
        .collect();
    Ok(Json(json!({ "items": tree::nest(pages) })))
}
