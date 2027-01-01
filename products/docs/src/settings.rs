//! What Docs keeps about a workspace.

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    error::ApiError,
    http::Body,
    workspaces::{self, Workspace},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use crate::shared::lock_organisation;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route(
        "/workspaces/{key}/settings",
        get(get_settings).put(put_settings),
    )
}

#[derive(Serialize)]
struct Settings {
    workspace: String,
    agents_edit_directly: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewSettings {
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

async fn save(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace: &ChangeableWorkspace,
    agents_edit_directly: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO workspace_settings (organisation_id, workspace_id, agents_edit_directly)
         VALUES ($1, $2, $3)
         ON CONFLICT (organisation_id, workspace_id)
         DO UPDATE SET agents_edit_directly = excluded.agents_edit_directly",
    )
    .bind(organisation_id)
    .bind(workspace.id())
    .bind(agents_edit_directly)
    .execute(connection)
    .await?;
    Ok(())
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

async fn get_settings(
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

async fn put_settings(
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
    let changeable = actor.changeable_workspace(Some(&workspace.id))?;
    let direct = new.agents_edit_directly;
    save(&mut transaction, organisation, &changeable, direct).await?;
    let details = json!({ "agents_edit_directly": direct });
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
        agents_edit_directly: direct,
    }))
}
