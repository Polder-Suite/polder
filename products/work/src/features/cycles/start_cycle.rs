//! Starts a cycle: `POST /v1/projects/{key}/cycles/{id}/start`.

use crate::{
    domain::{
        cycle::{CycleId, CycleName, Goal, State},
        project::ProjectKey,
    },
    shared::begin_change,
};
use axum::extract::State as Extract;
use axum::{Json, extract::Path, http::HeaderMap, response::IntoResponse};
use chrono::{DateTime, NaiveDate, Utc};
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    error::ApiError,
    http::{check_version, etag},
};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool};

/// Starting the active cycle again changes nothing.
pub(super) async fn handle(
    Extract(pool): Extract<PgPool>,
    actor: Actor,
    Path((project, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    planner(&actor)?;
    let organisation = &actor.organisation_id;
    let mut transaction = begin_change(&pool, &actor).await?;
    let (mut cycle, workspace) = changeable(&mut transaction, &actor, &project, &id).await?;
    check_version(&headers, Some(cycle.version))?;
    refuse_completed(&cycle)?;
    if cycle.state == State::Planned {
        let active = active(&mut transaction, organisation, &cycle.project).await?;
        if let Some((active, name)) = active {
            let active = active.as_str();
            return Err(ApiError::conflict(
                "cycle_already_active",
                format!("The cycle {name} of {project} is still active"),
                format!(
                    "Complete it first with POST /v1/projects/{project}/cycles/{active}/complete"
                ),
            ));
        }
        start(&mut transaction, organisation, &workspace, &cycle.id).await?;
        audit::record(&mut transaction, &actor, "cycle.started", &id, json!({})).await?;
        (cycle, _) = existing(&mut transaction, &actor, &project, &id).await?;
    }
    transaction.commit().await?;
    Ok((etag(cycle.version), Json(cycle)))
}

/// The id and name of the active cycle of a project.
async fn active(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
) -> Result<Option<(CycleId, CycleName)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, name FROM cycles
         WHERE organisation_id = $1 AND project = $2 AND state = 'active'",
    )
    .bind(organisation_id)
    .bind(project)
    .fetch_optional(connection)
    .await
}

async fn start(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    id: &CycleId,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE cycles SET state = 'active', version = version + 1
         WHERE organisation_id = $1 AND id = $2",
    )
    .bind(organisation_id)
    .bind(id)
    .execute(connection)
    .await?;
    Ok(())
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

/// For a change, which also needs the right to change the workspace of the project.
async fn changeable(
    connection: &mut PgConnection,
    actor: &Actor,
    project: &str,
    id: &str,
) -> Result<(Cycle, ChangeableWorkspace), ApiError> {
    let (cycle, workspace) = existing(connection, actor, project, id).await?;
    let workspace = actor.changeable_workspace(Some(&workspace))?;
    Ok((cycle, workspace))
}

/// Who may plan: a person or their agent, not a service.
fn planner(actor: &Actor) -> Result<(), ApiError> {
    actor.require("projects:write")?;
    actor.person()?;
    Ok(())
}

fn refuse_completed(cycle: &Cycle) -> Result<(), ApiError> {
    if cycle.state != State::Completed {
        return Ok(());
    }
    Err(ApiError::conflict(
        "cycle_completed",
        format!("The cycle {} is completed", cycle.name),
        format!(
            "Use a cycle that is not completed, or plan one with POST /v1/projects/{}/cycles",
            cycle.project
        ),
    ))
}
