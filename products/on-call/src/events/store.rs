//! The queries on events.

use chrono::{DateTime, TimeDelta, Utc};
use polder_core::{access::ChangeableWorkspace, auth::Actor, limits};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool, types::Json as Jsonb};

use super::domain::Repaired;
use crate::alerts::{DedupKey, Service};

/// What an event did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Outcome {
    Created,
    Merged,
    Resolved,
    Ignored,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Merged => "merged",
            Self::Resolved => "resolved",
            Self::Ignored => "ignored",
        }
    }
}

/// Two events with the same key in one workspace wait for each other here, until the
/// transaction ends.
pub(super) async fn lock_key(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    service: &Service,
    key: &DedupKey,
) -> Result<(), sqlx::Error> {
    let lock = json!([actor.organisation_id, workspace.id(), service, key]).to_string();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(lock)
        .execute(connection)
        .await?;
    Ok(())
}

/// An event that was handled.
pub(super) struct Handled<'a> {
    pub id: &'a str,
    pub event: &'a Repaired,
    pub outcome: Outcome,
    pub alert_id: Option<&'a str>,
    pub at: DateTime<Utc>,
}

/// The table does not name a workspace, but only an event for one that may be changed is
/// stored.
pub(super) async fn insert(
    connection: &mut PgConnection,
    actor: &Actor,
    _workspace: &ChangeableWorkspace,
    handled: Handled<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO events (id, organisation_id, token_id, received_at, event, result, alert_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(handled.id)
    .bind(&actor.organisation_id)
    .bind(&actor.token_id)
    .bind(handled.at)
    .bind(Jsonb(handled.event))
    .bind(handled.outcome.as_str())
    .bind(handled.alert_id)
    .execute(connection)
    .await?;
    Ok(())
}

const KEPT_DAYS: i64 = 90;
const MOST_AT_ONCE: i64 = 10_000;

/// Deletes the oldest events, when limits are on. Their alerts stay. Returns whether there
/// may be more.
pub(crate) async fn forget_old(pool: &PgPool, now: DateTime<Utc>) -> Result<bool, sqlx::Error> {
    if !limits::are_on(pool).await? {
        return Ok(false);
    }
    let deleted = sqlx::query(
        "DELETE FROM events WHERE id IN
            (SELECT id FROM events WHERE received_at < $1 ORDER BY received_at LIMIT $2)",
    )
    .bind(now - TimeDelta::days(KEPT_DAYS))
    .bind(MOST_AT_ONCE)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(deleted == MOST_AT_ONCE.unsigned_abs())
}
