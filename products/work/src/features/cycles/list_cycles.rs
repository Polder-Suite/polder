//! Lists the cycles of a project: `GET /v1/projects/{key}/cycles`.

use crate::{
    domain::{
        cycle::{CycleId, CycleName, Goal, State},
        project::ProjectKey,
    },
    shared::{Page, limit, page},
};
use axum::extract::State as Extract;
use axum::{Json, extract::Path};
use chrono::{DateTime, NaiveDate, Utc};
use polder_core::{auth::Actor, error::ApiError, http::Query};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
pub(super) struct Filter {
    state: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

/// Latest start first. The cursor is the id of the last one.
pub(super) async fn handle(
    Extract(pool): Extract<PgPool>,
    actor: Actor,
    Path(project): Path<String>,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Cycle>>, ApiError> {
    actor.require("projects:read")?;
    let state = filter.state.as_deref().map(State::parse).transpose()?;
    let limit = limit(filter.limit);
    let mut connection = pool.acquire().await?;
    let found: Option<ProjectKey> = sqlx::query_scalar(
        "SELECT key FROM projects WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(&project)
    .bind(actor.readable())
    .fetch_optional(&mut *connection)
    .await?;
    let project = found.ok_or_else(|| unknown_project(&project))?;
    let cycles = list(
        &mut connection,
        &actor.organisation_id,
        &project,
        state,
        filter.cursor.as_deref(),
        limit + 1,
    )
    .await?;
    Ok(Json(page(cycles, limit, |cycle| {
        cycle.id.as_str().to_owned()
    })))
}

/// Latest start first, after the cycle with the id `after`.
async fn list(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
    state: Option<State>,
    after: Option<&str>,
    count: i64,
) -> Result<Vec<Cycle>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, project, name, goal, starts_on, ends_on, state, completed_at, version
         FROM cycles
         WHERE organisation_id = $1 AND project = $2 AND ($3::text IS NULL OR state = $3)
           AND ($4::text IS NULL OR (starts_on, id) < (SELECT starts_on, id FROM cycles
                WHERE organisation_id = $1 AND project = $2 AND id = $4))
         ORDER BY starts_on DESC, id DESC LIMIT $5",
    )
    .bind(organisation_id)
    .bind(project)
    .bind(state)
    .bind(after)
    .bind(count)
    .fetch_all(connection)
    .await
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

fn unknown_project(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no project {key}"),
        "Find it with GET /v1/projects, or create it with PUT /v1/projects/{key}",
    )
}
