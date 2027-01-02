//! Reads one cycle: `GET /v1/projects/{key}/cycles/{id}`.

use crate::domain::{
    cycle::{CycleId, CycleName, Goal, State},
    project::ProjectKey,
};
use axum::extract::State as Extract;
use axum::{Json, extract::Path, response::IntoResponse};
use chrono::{DateTime, NaiveDate, Utc};
use polder_core::{auth::Actor, error::ApiError, http::etag};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};

pub(super) async fn handle(
    Extract(pool): Extract<PgPool>,
    actor: Actor,
    Path((project, id)): Path<(String, String)>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("projects:read")?;
    let mut connection = pool.acquire().await?;
    let (cycle, _) = existing(&mut connection, &actor, &project, &id).await?;
    Ok((etag(cycle.version), Json(cycle)))
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub(super) struct Cycle {
    pub id: CycleId,
    pub project: ProjectKey,
    pub name: CycleName,
    pub goal: Option<Goal>,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    pub state: State,
    pub completed_at: Option<DateTime<Utc>>,
    pub version: i32,
}

async fn read(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
    id: &str,
) -> Result<Option<Cycle>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, project, name, goal, starts_on, ends_on, state, completed_at, version
         FROM cycles WHERE organisation_id = $1 AND project = $2 AND id = $3",
    )
    .bind(organisation_id)
    .bind(project)
    .bind(id)
    .fetch_optional(connection)
    .await
}

fn unknown(project: &str, id: &str) -> ApiError {
    ApiError::not_found(
        format!("{project} has no cycle {id}"),
        format!("Find it with GET /v1/projects/{project}/cycles"),
    )
}

/// The cycle and the id of its workspace, when the actor can see its project.
async fn existing(
    connection: &mut PgConnection,
    actor: &Actor,
    project: &str,
    id: &str,
) -> Result<(Cycle, String), ApiError> {
    let found: Option<(ProjectKey, String)> = sqlx::query_as(
        "SELECT key, workspace_id FROM projects WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(project)
    .bind(actor.readable())
    .fetch_optional(&mut *connection)
    .await?;
    let (key, workspace) = found.ok_or_else(|| unknown(project, id))?;
    let cycle = read(connection, &actor.organisation_id, &key, id)
        .await?
        .ok_or_else(|| unknown(project, id))?;
    Ok((cycle, workspace))
}
