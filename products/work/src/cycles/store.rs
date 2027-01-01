//! The queries on cycles. Everything that writes is in a transaction of `begin_change`.

use chrono::{DateTime, NaiveDate, Utc};
use polder_core::{access::ChangeableWorkspace, id};
use serde::Serialize;
use sqlx::PgConnection;

use super::domain::{CycleId, CycleName, Goal, Plan, State};
use crate::projects::ProjectKey;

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

pub(super) async fn read(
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

/// Latest start first, after the cycle with the id `after`.
pub(super) async fn list(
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

/// Returns the id of the new cycle.
pub(super) async fn insert(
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

pub(super) async fn update(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    id: &CycleId,
    plan: &Plan,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE cycles SET name = $3, goal = $4, starts_on = $5, ends_on = $6,
             version = version + 1
         WHERE organisation_id = $1 AND id = $2",
    )
    .bind(organisation_id)
    .bind(id)
    .bind(plan.name())
    .bind(plan.goal())
    .bind(plan.starts_on())
    .bind(plan.ends_on())
    .execute(connection)
    .await?;
    Ok(())
}

/// The id and name of the active cycle of a project.
pub(super) async fn active(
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

pub(super) async fn start(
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

pub(super) async fn complete(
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
