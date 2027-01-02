//! The queries on alerts, their timeline and their pages.

use chrono::{DateTime, Utc};
use polder_core::{access::ChangeableWorkspace, audit, auth::Actor, error::ApiError, id};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, types::Json as Jsonb};

use super::domain::{DedupKey, EntryKind, NewAlert, Service, Status};
use crate::{
    people::Person,
    policies::{Method, Position, Step},
    severity::Severity,
};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub(crate) struct Alert {
    pub id: String,
    /// The key of its workspace. Empty only for someone who was paged and cannot see it.
    pub workspace: Option<String>,
    #[serde(skip)]
    workspace_id: String,
    pub service: String,
    #[sqlx(try_from = "String")]
    pub(super) status: Status,
    pub severity: i16,
    pub title: String,
    pub details: Value,
    pub links: Vec<String>,
    pub event_count: i32,
    pub triggered_at: DateTime<Utc>,
    pub acknowledged_at: Option<DateTime<Utc>>,
    pub acknowledged_by: Option<String>,
    pub resolved_at: Option<DateTime<Utc>>,
    /// When the next person is paged, if nobody takes the alert.
    pub next_step_at: Option<DateTime<Utc>>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct Entry {
    at: DateTime<Utc>,
    kind: String,
    person: Option<String>,
    details: Value,
}

/// An alert that may be changed, held until the transaction ends. Made only for an actor
/// who may change its workspace or who was paged for it, for an event in a workspace
/// that its sender may change, and for the worker.
pub(crate) struct HeldAlert(String);

impl HeldAlert {
    pub fn id(&self) -> &str {
        &self.0
    }
}

/// What a list is asked for.
pub(super) struct Wanted<'a> {
    pub statuses: Vec<Status>,
    pub service: Option<&'a str>,
    pub workspace_id: Option<&'a str>,
    /// Only those before the one with this id.
    pub before: Option<&'a str>,
    pub limit: i64,
}

/// Every column, and the key of the workspace.
macro_rules! alert {
    () => {
        "*, (SELECT key FROM workspaces w WHERE w.id = alerts.workspace_id) AS workspace"
    };
}

/// Newest first. Those that the actor can see, and those that they were paged for.
pub(super) async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    wanted: Wanted<'_>,
) -> Result<Vec<Alert>, sqlx::Error> {
    let statuses: Vec<&str> = wanted.statuses.into_iter().map(Status::as_str).collect();
    let alerts: Vec<Alert> = sqlx::query_as(concat!(
        "SELECT ",
        alert!(),
        " FROM alerts
         WHERE organisation_id = $1 AND status = ANY($2) AND ($3::text IS NULL OR service = $3)
           AND ($4::text IS NULL OR id < $4)
           AND ($6::text IS NULL OR workspace_id = $6
                OR (NOT workspace_id = ANY($7) AND EXISTS (SELECT 1 FROM pages
                    WHERE pages.alert_id = alerts.id AND pages.person_key = $8)))
           AND ($7::text[] IS NULL OR workspace_id = ANY($7)
                OR EXISTS (SELECT 1 FROM pages
                    WHERE pages.alert_id = alerts.id AND pages.person_key = $8))
         ORDER BY id DESC LIMIT $5"
    ))
    .bind(&actor.organisation_id)
    .bind(statuses)
    .bind(wanted.service)
    .bind(wanted.before)
    .bind(wanted.limit)
    .bind(wanted.workspace_id)
    .bind(actor.readable())
    .bind(&actor.person_key)
    .fetch_all(connection)
    .await?;
    Ok(alerts.into_iter().map(|alert| seen(actor, alert)).collect())
}

pub(super) async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Alert, ApiError> {
    let alert: Option<Alert> = sqlx::query_as(concat!(
        "SELECT ",
        alert!(),
        " FROM alerts WHERE organisation_id = $1 AND id = $2"
    ))
    .bind(&actor.organisation_id)
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    visible(connection, actor, id, alert).await
}

/// Does not check who asks. That is for [`find`].
pub(super) async fn timeline(pool: &PgPool, id: &str) -> Result<Vec<Entry>, sqlx::Error> {
    sqlx::query_as(
        "SELECT at, kind, person_key AS person, details FROM alert_timeline
         WHERE alert_id = $1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(pool)
    .await
}

/// For a change, which also needs the right to change its workspace, or being paged.
pub(super) async fn lock(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<(HeldAlert, Alert), ApiError> {
    let alert: Option<Alert> = sqlx::query_as(concat!(
        "SELECT ",
        alert!(),
        " FROM alerts WHERE organisation_id = $1 AND id = $2 FOR UPDATE"
    ))
    .bind(&actor.organisation_id)
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let alert = visible(connection, actor, id, alert).await?;
    if !is_paged(connection, actor, id).await? {
        actor.require_change(Some(&alert.workspace_id))?;
    }
    Ok((HeldAlert(alert.id.clone()), alert))
}

/// The alert when the actor can see it, and else as if it does not exist.
async fn visible(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
    alert: Option<Alert>,
) -> Result<Alert, ApiError> {
    let unknown = || {
        ApiError::not_found(
            format!("There is no alert {id}"),
            "Find the id with GET /v1/alerts",
        )
    };
    let alert = alert.ok_or_else(unknown)?;
    if actor.may_read(Some(&alert.workspace_id)) || is_paged(connection, actor, id).await? {
        return Ok(seen(actor, alert));
    }
    Err(unknown())
}

/// Whether the actor, or the person an agent acts for, was paged for this alert. Then they
/// can see and handle it without being a member of its workspace. A schedule can hold
/// anybody of the organisation, and whoever is woken up must be able to act.
async fn is_paged(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages
         WHERE organisation_id = $1 AND alert_id = $2 AND person_key = $3)",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(&actor.person_key)
    .fetch_one(connection)
    .await
}

/// Does not name a workspace that the actor cannot see.
fn seen(actor: &Actor, mut alert: Alert) -> Alert {
    if !actor.may_read(Some(&alert.workspace_id)) {
        alert.workspace = None;
    }
    alert
}

pub(super) async fn acknowledge(
    connection: &mut PgConnection,
    actor: &Actor,
    alert: &HeldAlert,
    person: &Person,
    now: DateTime<Utc>,
) -> Result<Alert, sqlx::Error> {
    let changed: Alert = sqlx::query_as(concat!(
        "UPDATE alerts SET status = 'acknowledged', acknowledged_at = $2, acknowledged_by = $3,
            next_step_at = NULL
         WHERE id = $1 RETURNING ",
        alert!()
    ))
    .bind(alert.id())
    .bind(now)
    .bind(person)
    .fetch_one(&mut *connection)
    .await?;
    log(connection, actor, alert, now, EntryKind::Acknowledged).await?;
    Ok(seen(actor, changed))
}

/// By a person or an agent, and not by an event.
pub(super) async fn resolve_by_actor(
    connection: &mut PgConnection,
    actor: &Actor,
    alert: &HeldAlert,
    now: DateTime<Utc>,
) -> Result<Alert, sqlx::Error> {
    let changed: Alert = sqlx::query_as(concat!(
        "UPDATE alerts SET status = 'resolved', resolved_at = $2, next_step_at = NULL
         WHERE id = $1 RETURNING ",
        alert!()
    ))
    .bind(alert.id())
    .bind(now)
    .fetch_one(&mut *connection)
    .await?;
    log(connection, actor, alert, now, EntryKind::Resolved).await?;
    Ok(seen(actor, changed))
}

/// The steps of the alert and how far it is.
pub(super) async fn progress(
    connection: &mut PgConnection,
    alert: &HeldAlert,
) -> Result<(Vec<Step>, Position), sqlx::Error> {
    let (Jsonb(steps), started_at, next_step): (Jsonb<Vec<Step>>, DateTime<Utc>, i32) =
        sqlx::query_as("SELECT steps, steps_start_at, next_step FROM alerts WHERE id = $1")
            .bind(alert.id())
            .fetch_one(connection)
            .await?;
    Ok((steps, position(started_at, next_step)))
}

fn position(started_at: DateTime<Utc>, next_step: i32) -> Position {
    Position {
        started_at,
        next_step: usize::try_from(next_step).unwrap_or_default(),
    }
}

/// Makes the next step due now, with the position where that is so.
pub(super) async fn escalate(
    connection: &mut PgConnection,
    actor: &Actor,
    alert: &HeldAlert,
    position: Position,
    now: DateTime<Utc>,
) -> Result<Alert, sqlx::Error> {
    let changed: Alert = sqlx::query_as(concat!(
        "UPDATE alerts SET steps_start_at = $2, next_step_at = least(next_step_at, $3)
         WHERE id = $1 RETURNING ",
        alert!()
    ))
    .bind(alert.id())
    .bind(position.started_at)
    .bind(now)
    .fetch_one(&mut *connection)
    .await?;
    log(connection, actor, alert, now, EntryKind::Escalated).await?;
    Ok(seen(actor, changed))
}

/// Records what an actor did, in the timeline and in the audit log.
async fn log(
    connection: &mut PgConnection,
    actor: &Actor,
    alert: &HeldAlert,
    at: DateTime<Utc>,
    kind: EntryKind,
) -> Result<(), sqlx::Error> {
    let details = json!({ "actor": actor.kind.as_str() });
    let person = actor.person_key.as_deref();
    add_entry(connection, alert, at, kind, person, details).await?;
    let action = format!("alert.{}", kind.as_str());
    audit::record(connection, actor, &action, alert.id(), json!({})).await
}

/// `person` is the key of who did it or who it is about.
pub(crate) async fn add_entry(
    connection: &mut PgConnection,
    alert: &HeldAlert,
    at: DateTime<Utc>,
    kind: EntryKind,
    person: Option<&str>,
    details: Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO alert_timeline (alert_id, at, kind, person_key, details)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(alert.id())
    .bind(at)
    .bind(kind.as_str())
    .bind(person)
    .bind(details)
    .execute(connection)
    .await?;
    Ok(())
}

/// The open alert that events with this key belong to.
pub(crate) async fn open_with_key(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    service: &Service,
    key: &DedupKey,
) -> Result<Option<HeldAlert>, sqlx::Error> {
    let found: Option<String> = sqlx::query_scalar(
        // The index has the hash of the key.
        "SELECT id FROM alerts WHERE organisation_id = $1 AND workspace_id = $2
           AND service = $3 AND md5(dedup_key) = md5($4) AND dedup_key = $4
           AND status <> 'resolved'
         FOR UPDATE",
    )
    .bind(&actor.organisation_id)
    .bind(workspace.id())
    .bind(service)
    .bind(key)
    .fetch_optional(connection)
    .await?;
    Ok(found.map(HeldAlert))
}

/// Counts one more event. The most serious one decides.
pub(crate) async fn merge(
    connection: &mut PgConnection,
    alert: &HeldAlert,
    severity: Severity,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE alerts SET event_count = event_count + 1, severity = least(severity, $2)
         WHERE id = $1",
    )
    .bind(alert.id())
    .bind(severity)
    .execute(connection)
    .await?;
    Ok(())
}

/// Because an event says that it is over.
pub(crate) async fn resolve(
    connection: &mut PgConnection,
    alert: &HeldAlert,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE alerts SET status = 'resolved', resolved_at = $2, next_step_at = NULL
         WHERE id = $1",
    )
    .bind(alert.id())
    .bind(now)
    .execute(connection)
    .await?;
    Ok(())
}

pub(crate) async fn insert(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    new: NewAlert<'_>,
    now: DateTime<Utc>,
) -> Result<HeldAlert, sqlx::Error> {
    let id = id::new("alr");
    sqlx::query(
        "INSERT INTO alerts
            (id, organisation_id, service, dedup_key, status, severity, title, details,
             links, triggered_at, steps, steps_start_at, next_step_at, workspace_id)
         VALUES ($1, $2, $3, $4, 'triggered', $5, $6, $7, $8, $9, $10, $9, $11, $12)",
    )
    .bind(&id)
    .bind(&actor.organisation_id)
    .bind(new.service)
    .bind(new.dedup_key.map_or(id.as_str(), DedupKey::as_str))
    .bind(new.severity)
    .bind(new.title)
    .bind(new.details)
    .bind(new.links)
    .bind(now)
    .bind(Jsonb(&new.steps))
    // The worker decides when the first step is due.
    .bind((!new.steps.is_empty()).then_some(now))
    .bind(workspace.id())
    .execute(connection)
    .await?;
    Ok(HeldAlert(id))
}

/// An alert with a step that is due.
pub(crate) struct Due {
    pub alert: HeldAlert,
    pub organisation_id: String,
    pub steps: Vec<Step>,
    pub position: Position,
}

#[derive(sqlx::FromRow)]
struct DueRow {
    id: String,
    organisation_id: String,
    steps: Jsonb<Vec<Step>>,
    steps_start_at: DateTime<Utc>,
    next_step: i32,
}

/// One that no other worker holds, and none of `except`.
pub(crate) async fn next_due(
    connection: &mut PgConnection,
    now: DateTime<Utc>,
    except: &[String],
) -> Result<Option<Due>, sqlx::Error> {
    let found: Option<DueRow> = sqlx::query_as(
        "SELECT id, organisation_id, steps, steps_start_at, next_step FROM alerts
         WHERE next_step_at <= $1 AND id <> ALL($2)
         ORDER BY next_step_at LIMIT 1 FOR UPDATE SKIP LOCKED",
    )
    .bind(now)
    .bind(except)
    .fetch_optional(connection)
    .await?;
    Ok(found.map(|row| Due {
        alert: HeldAlert(row.id),
        organisation_id: row.organisation_id,
        steps: row.steps.0,
        position: position(row.steps_start_at, row.next_step),
    }))
}

/// Stores a page that must be delivered, and returns its id.
pub(crate) async fn add_page(
    connection: &mut PgConnection,
    due: &Due,
    step: usize,
    person: &str,
    notify: &[Method],
    now: DateTime<Utc>,
) -> Result<String, sqlx::Error> {
    let id = id::new("pag");
    sqlx::query(
        "INSERT INTO pages
            (id, organisation_id, alert_id, step, person_key, notify, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&id)
    .bind(&due.organisation_id)
    .bind(due.alert.id())
    .bind(step as i32)
    .bind(person)
    .bind(Jsonb(notify))
    .bind(now)
    .execute(connection)
    .await?;
    Ok(id)
}

/// Saves how far the alert is, and when to come back.
pub(crate) async fn move_on(
    connection: &mut PgConnection,
    alert: &HeldAlert,
    position: Position,
    next_at: Option<DateTime<Utc>>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE alerts SET steps_start_at = $2, next_step = $3, next_step_at = $4 WHERE id = $1",
    )
    .bind(alert.id())
    .bind(position.started_at)
    .bind(position.next_step as i32)
    .bind(next_at)
    .execute(connection)
    .await?;
    Ok(())
}
