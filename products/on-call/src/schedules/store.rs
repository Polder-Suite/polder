//! The queries on schedules and their overrides.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use polder_core::{access::ChangeableWorkspace, auth::Actor, domain::Key, error::ApiError, id};
use sqlx::{PgConnection, types::Json as Jsonb};

use super::{
    domain::{CheckedRotation, Period},
    rotation::{Override, Rotation},
};
use crate::people::Person;

/// A schedule in a workspace that the actor may change. Only [`changeable`] makes one.
pub(super) struct ChangeableSchedule {
    id: String,
    workspace: ChangeableWorkspace,
}

impl ChangeableSchedule {
    pub fn workspace_id(&self) -> &str {
        self.workspace.id().unwrap_or_default()
    }
}

/// A schedule that is there, and where.
#[derive(sqlx::FromRow)]
pub(super) struct Found {
    pub version: i32,
    pub workspace_id: String,
    /// The key of the workspace.
    pub workspace: String,
    pub rotation: Jsonb<Rotation>,
}

/// One change at a time per organisation, for schedules and policies together. So no
/// step can start to use a schedule that is moving, and two new defaults cannot collide.
pub(crate) async fn lock_rota(
    connection: &mut PgConnection,
    actor: &Actor,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT 1 FROM organisations WHERE id = $1 FOR NO KEY UPDATE")
        .bind(&actor.organisation_id)
        .execute(connection)
        .await?;
    Ok(())
}

/// The id of every schedule that the actor can see, and the key of its workspace.
pub(super) async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: Option<&str>,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT s.id, w.key FROM schedules s JOIN workspaces w ON w.id = s.workspace_id
         WHERE s.organisation_id = $1 AND ($2::text IS NULL OR s.workspace_id = $2)
           AND ($3::text[] IS NULL OR s.workspace_id = ANY($3))
         ORDER BY s.id",
    )
    .bind(&actor.organisation_id)
    .bind(workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// Only one that the actor can see.
pub(super) async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Option<Found>, sqlx::Error> {
    sqlx::query_as(
        "SELECT s.rotation, s.version, w.key AS workspace, w.id AS workspace_id
         FROM schedules s JOIN workspaces w ON w.id = s.workspace_id
         WHERE s.organisation_id = $1 AND s.id = $2
           AND ($3::text[] IS NULL OR s.workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await
}

/// Holds the schedule until the transaction ends. Also one that the actor cannot see,
/// so ask that first.
pub(super) async fn lock(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &Key,
) -> Result<Option<Found>, sqlx::Error> {
    sqlx::query_as(
        "SELECT s.version, w.id AS workspace_id, w.key AS workspace, s.rotation
         FROM schedules s JOIN workspaces w ON w.id = s.workspace_id
         WHERE s.organisation_id = $1 AND s.id = $2 FOR UPDATE OF s",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .fetch_optional(connection)
    .await
}

/// Who takes over now or later.
pub(super) async fn people_in_overrides(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT person_key FROM overrides
         WHERE organisation_id = $1 AND schedule_id = $2 AND ends_at > now()",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .fetch_all(connection)
    .await
}

/// Adds a schedule to this workspace, or changes it, and returns its version. One that
/// exists stays where it is.
pub(super) async fn save(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    id: &Key,
    rotation: &CheckedRotation,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO schedules AS s (organisation_id, id, rotation, workspace_id)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (organisation_id, id)
         DO UPDATE SET rotation = excluded.rotation, version = s.version + 1
         RETURNING version",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(Jsonb(rotation))
    .bind(workspace.id())
    .fetch_one(connection)
    .await
}

/// Nothing for a schedule that the actor cannot see, and an error for one that they can
/// see and not change.
pub(super) async fn changeable(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Option<ChangeableSchedule>, ApiError> {
    let found: Option<String> = sqlx::query_scalar(
        "SELECT workspace_id FROM schedules WHERE organisation_id = $1 AND id = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    let Some(workspace_id) = found else {
        return Ok(None);
    };
    Ok(Some(ChangeableSchedule {
        id: id.to_owned(),
        workspace: actor.changeable_workspace(Some(&workspace_id))?,
    }))
}

/// Returns the id of the override.
pub(super) async fn add_override(
    connection: &mut PgConnection,
    actor: &Actor,
    schedule: &ChangeableSchedule,
    person: &Person,
    period: Period,
) -> Result<String, sqlx::Error> {
    let id = id::new("ovr");
    sqlx::query(
        "INSERT INTO overrides (id, organisation_id, schedule_id, person_key, starts_at, ends_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(&id)
    .bind(&actor.organisation_id)
    .bind(&schedule.id)
    .bind(person)
    .bind(period.from())
    .bind(period.until())
    .execute(connection)
    .await?;
    Ok(id)
}

/// Returns who would have taken over, from when and until when.
pub(super) async fn remove_override(
    connection: &mut PgConnection,
    actor: &Actor,
    schedule: &ChangeableSchedule,
    id: &str,
) -> Result<Option<(String, DateTime<Utc>, DateTime<Utc>)>, sqlx::Error> {
    sqlx::query_as(
        "DELETE FROM overrides WHERE organisation_id = $1 AND schedule_id = $2 AND id = $3
         RETURNING person_key, starts_at, ends_at",
    )
    .bind(&actor.organisation_id)
    .bind(&schedule.id)
    .bind(id)
    .fetch_optional(connection)
    .await
}

/// Which of these schedules are in the workspace.
pub(crate) async fn in_workspace(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: &str,
    ids: &[String],
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM schedules WHERE organisation_id = $1 AND id = ANY($2)
           AND workspace_id = $3",
    )
    .bind(&actor.organisation_id)
    .bind(ids)
    .bind(workspace_id)
    .fetch_all(connection)
    .await
}

/// Which of these schedules exist and the actor cannot see.
pub(super) async fn hidden(
    connection: &mut PgConnection,
    actor: &Actor,
    ids: &[String],
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM schedules WHERE organisation_id = $1 AND id = ANY($2)
           AND NOT ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(ids)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// Rotations with the overrides that end after `after`.
pub(crate) type Schedules = HashMap<String, (Rotation, Vec<Override>)>;

#[derive(sqlx::FromRow)]
struct OverrideRow {
    id: String,
    schedule_id: String,
    person_key: String,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
}

pub(crate) async fn load(
    connection: &mut PgConnection,
    organisation_id: &str,
    ids: &[String],
    after: DateTime<Utc>,
) -> Result<Schedules, sqlx::Error> {
    let rotations: Vec<(String, Jsonb<Rotation>)> = sqlx::query_as(
        "SELECT id, rotation FROM schedules WHERE organisation_id = $1 AND id = ANY($2)",
    )
    .bind(organisation_id)
    .bind(ids)
    .fetch_all(&mut *connection)
    .await?;
    let mut schedules: Schedules = rotations
        .into_iter()
        .map(|(id, rotation)| (id, (rotation.0, Vec::new())))
        .collect();
    let overrides: Vec<OverrideRow> = sqlx::query_as(
        "SELECT id, schedule_id, person_key, starts_at, ends_at FROM overrides
         WHERE organisation_id = $1 AND schedule_id = ANY($2) AND ends_at > $3 ORDER BY number",
    )
    .bind(organisation_id)
    .bind(ids)
    .bind(after)
    .fetch_all(connection)
    .await?;
    for row in overrides {
        if let Some((_, list)) = schedules.get_mut(&row.schedule_id) {
            list.push(Override {
                id: row.id,
                person: row.person_key,
                from: row.starts_at,
                until: row.ends_at,
            });
        }
    }
    Ok(schedules)
}
