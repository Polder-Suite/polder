//! Ends a cycle and moves what is not done:
//! `POST /v1/projects/{key}/cycles/{id}/complete`.

use crate::{
    domain::{
        cycle::{CycleId, CycleName, Goal, State},
        history::{Differences, Event},
        item::ItemKey,
        project::ProjectKey,
    },
    shared::begin_change,
};
use axum::extract::State as Extract;
use axum::{Json, extract::Path, http::HeaderMap};
use chrono::{DateTime, NaiveDate, Utc};
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, check_version},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Complete {
    /// The id of a cycle that is not completed, or `backlog`.
    unfinished_to: String,
}

/// Ends the active cycle and moves what is not done, in one transaction.
pub(super) async fn handle(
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
        target => Some(open_cycle(&mut transaction, organisation, &cycle.project, target).await?),
    };
    let moved = carry_over(
        &mut transaction,
        &actor,
        &workspace,
        &cycle.project,
        &cycle.id,
        target.as_ref(),
    )
    .await?;
    finish(&mut transaction, organisation, &workspace, &cycle.id).await?;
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

/// Moves what is not done from one cycle to another, or to the backlog.
async fn carry_over(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    project: &ProjectKey,
    from: &CycleId,
    to: Option<&CycleId>,
) -> Result<Vec<ItemKey>, ApiError> {
    let organisation = &actor.organisation_id;
    let mut numbers = change_cycle(connection, organisation, workspace, project, from, to).await?;
    numbers.sort_unstable();
    let mut moved = Vec::new();
    for number in numbers {
        let item = ItemKey {
            project: project.clone(),
            number,
        };
        let mut differences = Differences::default();
        differences.add("cycle", json!(from), json!(to));
        remember(
            connection,
            actor,
            workspace,
            &item,
            Event::Changed,
            differences,
        )
        .await?;
        moved.push(item);
    }
    Ok(moved)
}

/// Moves what is not done to another cycle, or to none, and returns the numbers.
async fn change_cycle(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    project: &ProjectKey,
    from: &CycleId,
    to: Option<&CycleId>,
) -> Result<Vec<i32>, sqlx::Error> {
    sqlx::query_scalar(
        "UPDATE items i SET cycle = $4, updated_at = now(), version = version + 1
         FROM statuses s
         WHERE i.organisation_id = $1 AND i.project = $2 AND i.cycle = $3
           AND s.id = i.status AND s.grp <> 'done'
         RETURNING i.number",
    )
    .bind(organisation_id)
    .bind(project)
    .bind(from)
    .bind(to)
    .fetch_all(connection)
    .await
}

async fn finish(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    id: &CycleId,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE cycles SET state = 'completed', completed_at = now(), version = version + 1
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

/// The cycle must be able to take items.
async fn open_cycle(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
    id: &str,
) -> Result<CycleId, ApiError> {
    let found: Option<(CycleId, CycleName, State)> = sqlx::query_as(
        "SELECT id, name, state FROM cycles
         WHERE organisation_id = $1 AND project = $2 AND id = $3",
    )
    .bind(organisation_id)
    .bind(project)
    .bind(id)
    .fetch_optional(connection)
    .await?;
    let (cycle, name, state) = found.ok_or_else(|| {
        ApiError::invalid(
            format!("{project} has no cycle {id}"),
            format!("Find it with GET /v1/projects/{project}/cycles, or leave cycle out"),
        )
    })?;
    if state == State::Completed {
        return Err(ApiError::conflict(
            "cycle_completed",
            format!("The cycle {name} is completed"),
            format!(
                "Use a cycle that is not completed, or plan one with \
                 POST /v1/projects/{project}/cycles"
            ),
        ));
    }
    Ok(cycle)
}

/// Part of the change that it is about, in the same transaction.
async fn remember(
    connection: &mut PgConnection,
    actor: &Actor,
    _workspace: &ChangeableWorkspace,
    item: &ItemKey,
    event: Event,
    differences: Differences,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO item_history
            (organisation_id, project, number, at, person_key, actor, kind, changes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(Utc::now())
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(event.as_str())
    .bind(differences.into_value())
    .execute(connection)
    .await?;
    Ok(())
}
