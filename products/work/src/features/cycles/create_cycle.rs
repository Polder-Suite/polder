//! Plans a cycle: `POST /v1/projects/{key}/cycles`.

use crate::{
    domain::{
        cycle::{CycleId, CycleName, Goal, Plan, State},
        project::ProjectKey,
    },
    shared::begin_change,
};
use axum::extract::State as Extract;
use axum::{Json, extract::Path, http::StatusCode, response::IntoResponse};
use chrono::{DateTime, NaiveDate, Utc};
use polder_core::id;
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, etag},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewCycle {
    name: String,
    goal: Option<String>,
    starts_on: NaiveDate,
    ends_on: NaiveDate,
}

pub(super) async fn handle(
    Extract(pool): Extract<PgPool>,
    actor: Actor,
    Path(project): Path<String>,
    Body(new): Body<NewCycle>,
) -> Result<impl IntoResponse, ApiError> {
    planner(&actor)?;
    let plan = Plan::parse(&new.name, new.goal, new.starts_on, new.ends_on)?;
    let organisation = &actor.organisation_id;
    let mut transaction = begin_change(&pool, &actor).await?;
    let open = open_project(&mut transaction, &actor, &project).await?;
    let id = insert(
        &mut transaction,
        organisation,
        &open.workspace,
        &open.key,
        &plan,
    )
    .await?;
    let (cycle, _) = existing(&mut transaction, &actor, &project, &id).await?;
    audit::record(&mut transaction, &actor, "cycle.created", &id, json!(cycle)).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, etag(cycle.version), Json(cycle)))
}

/// Returns the id of the new cycle.
async fn insert(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    project: &ProjectKey,
    plan: &Plan,
) -> Result<String, sqlx::Error> {
    let id = id::new("cyc");
    sqlx::query(
        "INSERT INTO cycles (id, organisation_id, project, name, goal, starts_on, ends_on)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&id)
    .bind(organisation_id)
    .bind(project)
    .bind(plan.name())
    .bind(plan.goal())
    .bind(plan.starts_on())
    .bind(plan.ends_on())
    .execute(connection)
    .await?;
    Ok(id)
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

/// Who may plan: a person or their agent, not a service.
fn planner(actor: &Actor) -> Result<(), ApiError> {
    actor.require("projects:write")?;
    actor.person()?;
    Ok(())
}

/// A project that the actor may add to.
pub(super) struct Open {
    pub key: ProjectKey,
    pub workspace: ChangeableWorkspace,
}

/// Refuses a project that the actor cannot see or change, or whose workspace takes
/// nothing new.
async fn open_project(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Open, ApiError> {
    let found: Option<(ProjectKey, String)> = sqlx::query_as(
        "SELECT key, workspace_id FROM projects WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(&mut *connection)
    .await?;
    let (project, workspace_id) = found.ok_or_else(|| unknown_project(key))?;
    let workspace = actor.changeable_workspace(Some(&workspace_id))?;
    workspaces::check_open_id(connection, &actor.organisation_id, &workspace_id).await?;
    Ok(Open {
        key: project,
        workspace,
    })
}

fn unknown_project(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no project {key}"),
        "Find it with GET /v1/projects, or create it with PUT /v1/projects/{key}",
    )
}
