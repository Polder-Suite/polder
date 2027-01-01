//! The routes for cycles.

use axum::{
    Json,
    extract::{Path, State as Extract},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::NaiveDate;
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query, check_version, etag},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{
    domain::{Goal, Plan, State},
    open, refuse_completed,
    store::{self, Cycle},
};
use crate::{
    items, projects,
    shared::{Page, begin_change, limit, nullable, page},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewCycle {
    name: String,
    goal: Option<String>,
    starts_on: NaiveDate,
    ends_on: NaiveDate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CycleChanges {
    name: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    goal: Option<Option<String>>,
    starts_on: Option<NaiveDate>,
    ends_on: Option<NaiveDate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Complete {
    /// The id of a cycle that is not completed, or `backlog`.
    unfinished_to: String,
}

#[derive(Deserialize)]
pub(super) struct Filter {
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

/// The cycle and the id of its workspace, when the actor can see its project.
async fn existing(
    connection: &mut PgConnection,
    actor: &Actor,
    project: &str,
    id: &str,
) -> Result<(Cycle, String), ApiError> {
    let found = projects::find(connection, actor, project)
        .await?
        .ok_or_else(|| unknown(project, id))?;
    let cycle = store::read(connection, &actor.organisation_id, &found.key, id)
        .await?
        .ok_or_else(|| unknown(project, id))?;
    Ok((cycle, found.workspace_id))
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

/// Who may plan: a person, not an agent or a service.
fn planner(actor: &Actor) -> Result<(), ApiError> {
    actor.require("projects:write")?;
    actor.refuse_agent()?;
    actor.person()?;
    Ok(())
}

/// Latest start first. The cursor is the id of the last one.
pub(super) async fn list(
    Extract(pool): Extract<PgPool>,
    actor: Actor,
    Path(project): Path<String>,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Cycle>>, ApiError> {
    actor.require("projects:read")?;
    let state = filter.state.as_deref().map(State::parse).transpose()?;
    let limit = limit(filter.limit);
    let mut connection = pool.acquire().await?;
    let project = projects::find(&mut connection, &actor, &project)
        .await?
        .ok_or_else(|| projects::unknown(&project))?
        .key;
    let cycles = store::list(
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

pub(super) async fn get(
    Extract(pool): Extract<PgPool>,
    actor: Actor,
    Path((project, id)): Path<(String, String)>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("projects:read")?;
    let mut connection = pool.acquire().await?;
    let (cycle, _) = existing(&mut connection, &actor, &project, &id).await?;
    Ok((etag(cycle.version), Json(cycle)))
}

pub(super) async fn post(
    Extract(pool): Extract<PgPool>,
    actor: Actor,
    Path(project): Path<String>,
    Body(new): Body<NewCycle>,
) -> Result<impl IntoResponse, ApiError> {
    planner(&actor)?;
    let plan = Plan::parse(&new.name, new.goal, new.starts_on, new.ends_on)?;
    let organisation = &actor.organisation_id;
    let mut transaction = begin_change(&pool, &actor).await?;
    let open = projects::open(&mut transaction, &actor, &project).await?;
    let id = store::insert(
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

pub(super) async fn patch(
    Extract(pool): Extract<PgPool>,
    actor: Actor,
    Path((project, id)): Path<(String, String)>,
    headers: HeaderMap,
    Body(changes): Body<CycleChanges>,
) -> Result<impl IntoResponse, ApiError> {
    planner(&actor)?;
    let mut transaction = begin_change(&pool, &actor).await?;
    let (cycle, workspace) = changeable(&mut transaction, &actor, &project, &id).await?;
    check_version(&headers, Some(cycle.version))?;
    refuse_completed(&cycle)?;
    let plan = Plan::parse(
        changes.name.as_deref().unwrap_or(cycle.name.as_str()),
        changes
            .goal
            .unwrap_or_else(|| cycle.goal.map(Goal::into_string)),
        changes.starts_on.unwrap_or(cycle.starts_on),
        changes.ends_on.unwrap_or(cycle.ends_on),
    )?;
    store::update(
        &mut transaction,
        &actor.organisation_id,
        &workspace,
        &cycle.id,
        &plan,
    )
    .await?;
    let (cycle, _) = existing(&mut transaction, &actor, &project, &id).await?;
    audit::record(&mut transaction, &actor, "cycle.changed", &id, json!(cycle)).await?;
    transaction.commit().await?;
    Ok((etag(cycle.version), Json(cycle)))
}

/// Starting the active cycle again changes nothing.
pub(super) async fn start(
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
        let active = store::active(&mut transaction, organisation, &cycle.project).await?;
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
        store::start(&mut transaction, organisation, &workspace, &cycle.id).await?;
        audit::record(&mut transaction, &actor, "cycle.started", &id, json!({})).await?;
        (cycle, _) = existing(&mut transaction, &actor, &project, &id).await?;
    }
    transaction.commit().await?;
    Ok((etag(cycle.version), Json(cycle)))
}

/// Ends the active cycle and moves what is not done, in one transaction.
pub(super) async fn complete(
    Extract(pool): Extract<PgPool>,
    actor: Actor,
    Path((project, id)): Path<(String, String)>,
    headers: HeaderMap,
    Body(body): Body<Complete>,
) -> Result<Json<Value>, ApiError> {
    planner(&actor)?;
    let organisation = &actor.organisation_id;
    let mut transaction = begin_change(&pool, &actor).await?;
    let (cycle, workspace) = changeable(&mut transaction, &actor, &project, &id).await?;
    check_version(&headers, Some(cycle.version))?;
    if cycle.state != State::Active {
        let state = cycle.state.as_str();
        return Err(ApiError::conflict(
            "cycle_not_active",
            format!("The cycle {} is {state}, not active", cycle.name),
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
        target => Some(open(&mut transaction, organisation, &cycle.project, target).await?),
    };
    let moved = items::carry_over(
        &mut transaction,
        &actor,
        &workspace,
        &cycle.project,
        &cycle.id,
        target.as_ref(),
    )
    .await?;
    store::complete(&mut transaction, organisation, &workspace, &cycle.id).await?;
    let (cycle, _) = existing(&mut transaction, &actor, &project, &id).await?;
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
