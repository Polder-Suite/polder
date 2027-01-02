//! Reads one project: `GET /v1/projects/{key}`.

use crate::domain::project::{Group, ProjectKey, ProjectName, StatusId, StatusName};
use axum::{
    Json,
    extract::{Path, State},
    response::IntoResponse,
};
use polder_core::{auth::Actor, error::ApiError, http::etag};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("projects:read")?;
    let mut connection = pool.acquire().await?;
    let project = read(&mut connection, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    Ok((etag(project.version), Json(project)))
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Status {
    pub id: StatusId,
    pub name: StatusName,
    pub group: Group,
}

#[derive(Serialize)]
pub(super) struct Project {
    pub key: ProjectKey,
    pub name: ProjectName,
    /// The key of its workspace.
    pub workspace: String,
    pub statuses: Vec<Status>,
    pub version: i32,
}

/// The project, when there is one that the actor can see.
async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<Project>, sqlx::Error> {
    let organisation_id = &actor.organisation_id;
    let found: Option<(ProjectKey, ProjectName, i32, String)> = sqlx::query_as(
        "SELECT p.key, p.name, p.version, w.key FROM projects p
         JOIN workspaces w ON w.id = p.workspace_id
         WHERE p.organisation_id = $1 AND p.key = $2
           AND ($3::text[] IS NULL OR p.workspace_id = ANY($3))",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(&mut *connection)
    .await?;
    let Some((key, name, version, workspace)) = found else {
        return Ok(None);
    };
    let statuses = sqlx::query_as(
        r#"SELECT id, name, grp AS "group" FROM statuses
           WHERE organisation_id = $1 AND project = $2 ORDER BY position"#,
    )
    .bind(organisation_id)
    .bind(&key)
    .fetch_all(connection)
    .await?;
    Ok(Some(Project {
        key,
        name,
        workspace,
        statuses,
        version,
    }))
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no project {key}"),
        "Find it with GET /v1/projects, or create it with PUT /v1/projects/{key}",
    )
}
