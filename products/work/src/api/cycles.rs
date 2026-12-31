//! Cycles: a planned stretch of work in one project.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::{DateTime, NaiveDate, Utc};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query, check_version, etag},
    id,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{Page, items, limited, lock_organisation, nullable, page, projects, required};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Cycle {
    pub id: String,
    pub project: String,
    pub name: String,
    pub goal: Option<String>,
    pub starts_on: NaiveDate,
    pub ends_on: NaiveDate,
    /// `planned`, `active` or `completed`.
    pub state: String,
    pub completed_at: Option<DateTime<Utc>>,
    pub version: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewCycle {
    name: String,
    goal: Option<String>,
    starts_on: NaiveDate,
    ends_on: NaiveDate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CycleChanges {
    name: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    goal: Option<Option<String>>,
    starts_on: Option<NaiveDate>,
    ends_on: Option<NaiveDate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Complete {
    /// The id of a cycle that is not completed, or `backlog`.
    unfinished_to: String,
}

#[derive(Deserialize)]
pub struct Filter {
    state: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

fn unknown(project: &str, id: &str) -> ApiError {
    ApiError::not_found(
        format!("{project} has no cycle {id}"),
        format!("Find it with GET /v1/projects/{project}/cycles"),
    )
}

pub(crate) async fn read(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &str,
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

async fn existing(
    connection: &mut PgConnection,
    actor: &Actor,
    project: &str,
    id: &str,
) -> Result<Cycle, ApiError> {
    let visible = projects::workspace_of(connection, actor, project).await?;
    if visible.is_none() {
        return Err(unknown(project, id));
    }
    read(connection, &actor.organisation_id, project, id)
        .await?
        .ok_or_else(|| unknown(project, id))
}

/// For a change, which also needs the right to change the workspace of the project.
async fn changeable(
    connection: &mut PgConnection,
    actor: &Actor,
    project: &str,
    id: &str,
) -> Result<Cycle, ApiError> {
    let cycle = existing(connection, actor, project, id).await?;
    let workspace = projects::workspace_of(connection, actor, project).await?;
    actor.require_change(workspace.as_deref())?;
    Ok(cycle)
}

/// Latest start first. The cursor is the id of the last one.
pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(project): Path<String>,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Cycle>>, ApiError> {
    actor.require("projects:read")?;
    if let Some(state) = &filter.state
        && !["planned", "active", "completed"].contains(&state.as_str())
    {
        return Err(ApiError::invalid(
            format!("There is no state {state:?}"),
            "Use planned, active or completed",
        ));
    }
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let mut connection = pool.acquire().await?;
    projects::read(&mut connection, &actor, &project)
        .await?
        .ok_or_else(|| projects::unknown(&project))?;
    let cycles: Vec<Cycle> = sqlx::query_as(
        "SELECT id, project, name, goal, starts_on, ends_on, state, completed_at, version
         FROM cycles
         WHERE organisation_id = $1 AND project = $2 AND ($3::text IS NULL OR state = $3)
           AND ($4::text IS NULL OR (starts_on, id) < (SELECT starts_on, id FROM cycles
                WHERE organisation_id = $1 AND project = $2 AND id = $4))
         ORDER BY starts_on DESC, id DESC LIMIT $5",
    )
    .bind(&actor.organisation_id)
    .bind(&project)
    .bind(filter.state)
    .bind(filter.cursor)
    .bind(limit + 1)
    .fetch_all(&mut *connection)
    .await?;
    Ok(Json(page(cycles, limit, |cycle| cycle.id.clone())))
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((project, id)): Path<(String, String)>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("projects:read")?;
    let mut connection = pool.acquire().await?;
    let cycle = existing(&mut connection, &actor, &project, &id).await?;
    Ok((etag(cycle.version), Json(cycle)))
}

/// Who may plan: a person, not an agent or a service.
fn planner(actor: &Actor) -> Result<(), ApiError> {
    actor.require("projects:write")?;
    actor.refuse_agent()?;
    actor.person()?;
    Ok(())
}

fn check_fields(
    name: &str,
    goal: Option<&str>,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<String, ApiError> {
    if let Some(goal) = goal {
        limited("goal", goal, 1000)?;
    }
    if to < from {
        return Err(ApiError::invalid(
            "The cycle ends before it starts",
            "Send an ends_on that is not before starts_on",
        ));
    }
    required("name", name, 100)
}

pub async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(project): Path<String>,
    Body(new): Body<NewCycle>,
) -> Result<impl IntoResponse, ApiError> {
    planner(&actor)?;
    let name = check_fields(&new.name, new.goal.as_deref(), new.starts_on, new.ends_on)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    projects::check_open(&mut transaction, &actor, &project).await?;
    let id = id::new("cyc");
    sqlx::query(
        "INSERT INTO cycles (id, organisation_id, project, name, goal, starts_on, ends_on)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&id)
    .bind(&actor.organisation_id)
    .bind(&project)
    .bind(&name)
    .bind(&new.goal)
    .bind(new.starts_on)
    .bind(new.ends_on)
    .execute(&mut *transaction)
    .await?;
    let cycle = existing(&mut transaction, &actor, &project, &id).await?;
    audit::record(&mut transaction, &actor, "cycle.created", &id, json!(cycle)).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, etag(cycle.version), Json(cycle)))
}

fn completed(cycle: &Cycle) -> ApiError {
    ApiError::conflict(
        "cycle_completed",
        format!("The cycle {} is completed", cycle.name),
        format!(
            "Use a cycle that is not completed, or plan one with POST /v1/projects/{}/cycles",
            cycle.project
        ),
    )
}

/// The cycle must be able to take items.
pub(crate) async fn check_open(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &str,
    id: &str,
) -> Result<(), ApiError> {
    let cycle = read(connection, organisation_id, project, id)
        .await?
        .ok_or_else(|| {
            ApiError::invalid(
                format!("{project} has no cycle {id}"),
                format!("Find it with GET /v1/projects/{project}/cycles, or leave cycle out"),
            )
        })?;
    if cycle.state == "completed" {
        return Err(completed(&cycle));
    }
    Ok(())
}

pub async fn patch(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((project, id)): Path<(String, String)>,
    headers: HeaderMap,
    Body(changes): Body<CycleChanges>,
) -> Result<impl IntoResponse, ApiError> {
    planner(&actor)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let cycle = changeable(&mut transaction, &actor, &project, &id).await?;
    check_version(&headers, Some(cycle.version))?;
    if cycle.state == "completed" {
        return Err(completed(&cycle));
    }
    let goal = changes.goal.unwrap_or(cycle.goal);
    let starts_on = changes.starts_on.unwrap_or(cycle.starts_on);
    let ends_on = changes.ends_on.unwrap_or(cycle.ends_on);
    let name = check_fields(
        changes.name.as_deref().unwrap_or(&cycle.name),
        goal.as_deref(),
        starts_on,
        ends_on,
    )?;
    sqlx::query(
        "UPDATE cycles SET name = $3, goal = $4, starts_on = $5, ends_on = $6,
             version = version + 1
         WHERE organisation_id = $1 AND id = $2",
    )
    .bind(&actor.organisation_id)
    .bind(&id)
    .bind(&name)
    .bind(&goal)
    .bind(starts_on)
    .bind(ends_on)
    .execute(&mut *transaction)
    .await?;
    let cycle = existing(&mut transaction, &actor, &project, &id).await?;
    audit::record(&mut transaction, &actor, "cycle.changed", &id, json!(cycle)).await?;
    transaction.commit().await?;
    Ok((etag(cycle.version), Json(cycle)))
}

/// Starting the active cycle again changes nothing.
pub async fn start(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((project, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    planner(&actor)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let mut cycle = changeable(&mut transaction, &actor, &project, &id).await?;
    check_version(&headers, Some(cycle.version))?;
    if cycle.state == "completed" {
        return Err(completed(&cycle));
    }
    if cycle.state == "planned" {
        let active: Option<(String, String)> = sqlx::query_as(
            "SELECT id, name FROM cycles
             WHERE organisation_id = $1 AND project = $2 AND state = 'active'",
        )
        .bind(&actor.organisation_id)
        .bind(&project)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some((active, name)) = active {
            return Err(ApiError::conflict(
                "cycle_already_active",
                format!("The cycle {name} of {project} is still active"),
                format!(
                    "Complete it first with POST /v1/projects/{project}/cycles/{active}/complete"
                ),
            ));
        }
        sqlx::query(
            "UPDATE cycles SET state = 'active', version = version + 1
             WHERE organisation_id = $1 AND id = $2",
        )
        .bind(&actor.organisation_id)
        .bind(&id)
        .execute(&mut *transaction)
        .await?;
        audit::record(&mut transaction, &actor, "cycle.started", &id, json!({})).await?;
        cycle = existing(&mut transaction, &actor, &project, &id).await?;
    }
    transaction.commit().await?;
    Ok((etag(cycle.version), Json(cycle)))
}

/// Ends the active cycle and moves what is not done, in one transaction.
pub async fn complete(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((project, id)): Path<(String, String)>,
    headers: HeaderMap,
    Body(body): Body<Complete>,
) -> Result<Json<Value>, ApiError> {
    planner(&actor)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let cycle = changeable(&mut transaction, &actor, &project, &id).await?;
    check_version(&headers, Some(cycle.version))?;
    if cycle.state != "active" {
        return Err(ApiError::conflict(
            "cycle_not_active",
            format!("The cycle {} is {}, not active", cycle.name, cycle.state),
            "Only the active cycle can be completed",
        ));
    }
    let target = match body.unfinished_to.as_str() {
        "backlog" => None,
        target if target == id => {
            return Err(ApiError::invalid(
                "Unfinished items cannot stay in the cycle that ends",
                "Send another cycle, or backlog",
            ));
        }
        target => {
            check_open(&mut transaction, &actor.organisation_id, &project, target).await?;
            Some(target.to_owned())
        }
    };
    let moved =
        items::carry_over(&mut transaction, &actor, &project, &id, target.as_deref()).await?;
    sqlx::query(
        "UPDATE cycles SET state = 'completed', completed_at = now(), version = version + 1
         WHERE organisation_id = $1 AND id = $2",
    )
    .bind(&actor.organisation_id)
    .bind(&id)
    .execute(&mut *transaction)
    .await?;
    let cycle = existing(&mut transaction, &actor, &project, &id).await?;
    let result = json!({ "cycle": cycle, "moved": moved, "unfinished_to": body.unfinished_to });
    audit::record(
        &mut transaction,
        &actor,
        "cycle.completed",
        &id,
        json!({ "moved": moved, "unfinished_to": body.unfinished_to }),
    )
    .await?;
    transaction.commit().await?;
    Ok(Json(result))
}
