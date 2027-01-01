//! The queries on incidents and what belongs to them. Of alerts they only read, without
//! a lock: the pager must never wait for an incident.

use chrono::{DateTime, Utc};
use polder_core::{access::ChangeableWorkspace, auth::Actor, error::ApiError, id};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgConnection;

use super::domain::{Declaration, EntryKind, FollowUpText, Number, Role, Status};
use crate::people::Person;

macro_rules! select_incidents {
    () => {
        "SELECT i.number, i.title, i.severity, i.status, i.services, i.from_alert,
            i.declared_at, i.declared_by, i.declared_actor, i.resolved_at, i.version,
            (SELECT key FROM workspaces w WHERE w.id = i.workspace_id) AS workspace,
            i.workspace_id,
            (SELECT a.workspace_id FROM alerts a WHERE a.organisation_id = i.organisation_id
                AND a.id = i.from_alert) AS alert_workspace_id,
            (SELECT person_key FROM incident_roles r WHERE r.organisation_id = i.organisation_id
                AND r.incident_number = i.number AND r.role = 'lead') AS lead,
            (SELECT person_key FROM incident_roles r WHERE r.organisation_id = i.organisation_id
                AND r.incident_number = i.number AND r.role = 'investigator') AS investigator,
            (SELECT person_key FROM incident_roles r WHERE r.organisation_id = i.organisation_id
                AND r.incident_number = i.number AND r.role = 'communication') AS communication
         FROM incidents i"
    };
}

#[derive(sqlx::FromRow)]
struct Row {
    number: Number,
    workspace: String,
    workspace_id: String,
    alert_workspace_id: Option<String>,
    title: String,
    severity: i16,
    #[sqlx(try_from = "String")]
    status: Status,
    services: Vec<String>,
    from_alert: Option<String>,
    declared_at: DateTime<Utc>,
    declared_by: String,
    declared_actor: String,
    resolved_at: Option<DateTime<Utc>>,
    version: i32,
    lead: Option<String>,
    investigator: Option<String>,
    communication: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct Incident {
    pub key: String,
    /// The key of its workspace.
    pub workspace: String,
    pub title: String,
    pub severity: i16,
    pub(super) status: Status,
    pub services: Vec<String>,
    pub from_alert: Option<String>,
    pub declared_at: DateTime<Utc>,
    pub declared_by: String,
    /// `agent` when an agent declared it for that person.
    pub declared_actor: String,
    pub resolved_at: Option<DateTime<Utc>>,
    pub lead: Option<String>,
    pub investigator: Option<String>,
    pub communication: Option<String>,
    #[serde(skip)]
    pub(super) number: Number,
    #[serde(skip)]
    pub(super) version: i32,
    #[serde(skip)]
    workspace_id: String,
}

impl Incident {
    /// As this actor sees it: an alert that they cannot see is left out.
    fn seen_by(row: Row, actor: &Actor) -> Self {
        let from_alert = row
            .from_alert
            .filter(|_| actor.may_read(row.alert_workspace_id.as_deref()));
        Self {
            key: row.number.to_string(),
            workspace: row.workspace,
            title: row.title,
            severity: row.severity,
            status: row.status,
            services: row.services,
            from_alert,
            declared_at: row.declared_at,
            declared_by: row.declared_by,
            declared_actor: row.declared_actor,
            resolved_at: row.resolved_at,
            lead: row.lead,
            investigator: row.investigator,
            communication: row.communication,
            number: row.number,
            version: row.version,
            workspace_id: row.workspace_id,
        }
    }

    pub(super) fn holder(&self, role: Role) -> Option<&str> {
        match role {
            Role::Lead => self.lead.as_deref(),
            Role::Investigator => self.investigator.as_deref(),
            Role::Communication => self.communication.as_deref(),
        }
    }
}

/// An incident with what belongs to it.
#[derive(Serialize)]
pub(crate) struct Detail {
    #[serde(flatten)]
    pub incident: Incident,
    pub alerts: Vec<LinkedAlert>,
    pub follow_ups: Vec<FollowUp>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct LinkedAlert {
    id: String,
    service: String,
    title: String,
    status: String,
    severity: i16,
    acknowledged_by: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct FollowUp {
    /// Counts from 1 in the incident.
    pub id: i32,
    pub text: String,
    pub created_at: DateTime<Utc>,
    pub done_at: Option<DateTime<Utc>>,
    pub done_by: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct Entry {
    /// Empty for what comes from an alert, which cannot be corrected.
    pub id: Option<String>,
    pub at: DateTime<Utc>,
    /// `incident` or `alert`.
    pub source: String,
    pub kind: String,
    pub person: Option<String>,
    pub actor: Option<String>,
    pub details: Value,
    pub corrects: Option<String>,
    pub alert_id: Option<String>,
}

/// An incident in a workspace that the actor may change. Everything that changes one
/// asks for this, and only [`lock`] and [`insert`] make it.
pub(super) struct ChangeableIncident {
    number: Number,
}

impl ChangeableIncident {
    fn within(_workspace: &ChangeableWorkspace, number: Number) -> Self {
        Self { number }
    }
}

/// What a list is asked for.
pub(super) struct Wanted<'a> {
    pub statuses: Vec<Status>,
    pub service: Option<&'a str>,
    /// Only those declared from the alert with this id.
    pub alert: Option<&'a str>,
    pub workspace_id: Option<&'a str>,
    /// Only those before this one.
    pub before: Option<Number>,
    pub limit: i64,
}

/// Newest first. Only those that the actor can see.
pub(super) async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    wanted: Wanted<'_>,
) -> Result<Vec<Incident>, sqlx::Error> {
    let statuses: Vec<&str> = wanted.statuses.into_iter().map(Status::as_str).collect();
    let rows: Vec<Row> = sqlx::query_as(concat!(
        select_incidents!(),
        " WHERE i.organisation_id = $1 AND i.status = ANY($2)
            AND ($3::text IS NULL OR $3 = ANY(i.services))
            AND ($4::text IS NULL OR i.from_alert = $4 AND EXISTS (SELECT 1 FROM alerts a
                WHERE a.organisation_id = i.organisation_id AND a.id = i.from_alert
                  AND ($8::text[] IS NULL OR a.workspace_id = ANY($8))))
            AND ($5::integer IS NULL OR i.number < $5)
            AND ($7::text IS NULL OR i.workspace_id = $7)
            AND ($8::text[] IS NULL OR i.workspace_id = ANY($8))
          ORDER BY i.number DESC LIMIT $6"
    ))
    .bind(&actor.organisation_id)
    .bind(statuses)
    .bind(wanted.service)
    .bind(wanted.alert)
    .bind(wanted.before)
    .bind(wanted.limit)
    .bind(wanted.workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Incident::seen_by(row, actor))
        .collect())
}

/// `key` is as it was asked. One that the actor cannot see does not exist for them.
pub(super) async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Incident, ApiError> {
    let number = Number::parse(key).ok_or_else(|| unknown(key))?;
    let row: Option<Row> = sqlx::query_as(concat!(
        select_incidents!(),
        " WHERE i.organisation_id = $1 AND i.number = $2"
    ))
    .bind(&actor.organisation_id)
    .bind(number)
    .fetch_optional(connection)
    .await?;
    row.filter(|row| actor.may_read(Some(&row.workspace_id)))
        .map(|row| Incident::seen_by(row, actor))
        .ok_or_else(|| unknown(key))
}

/// [`find`], with what belongs to it.
pub(super) async fn detail(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Detail, ApiError> {
    let incident = find(connection, actor, key).await?;
    let alerts = match &incident.from_alert {
        None => Vec::new(),
        Some(alert_id) => {
            sqlx::query_as(
                "SELECT id, service, title, status, severity, acknowledged_by FROM alerts
                 WHERE organisation_id = $1 AND id = $2",
            )
            .bind(&actor.organisation_id)
            .bind(alert_id)
            .fetch_all(&mut *connection)
            .await?
        }
    };
    let follow_ups = follow_ups(connection, actor, incident.number).await?;
    Ok(Detail {
        incident,
        alerts,
        follow_ups,
    })
}

async fn follow_ups(
    connection: &mut PgConnection,
    actor: &Actor,
    number: Number,
) -> Result<Vec<FollowUp>, sqlx::Error> {
    sqlx::query_as(
        "SELECT number AS id, text, created_at, done_at, done_by FROM incident_follow_ups
         WHERE organisation_id = $1 AND incident_number = $2 ORDER BY number",
    )
    .bind(&actor.organisation_id)
    .bind(number)
    .fetch_all(connection)
    .await
}

/// The entries of the incident, and those of its alert, in order. The alert's
/// entries are read from the pager's own timeline and not stored again.
pub(super) async fn entries(
    connection: &mut PgConnection,
    actor: &Actor,
    incident: &Incident,
) -> Result<Vec<Entry>, sqlx::Error> {
    let mut entries: Vec<Entry> = sqlx::query_as(
        "SELECT id, at, source, kind, person, actor, details, corrects, alert_id FROM (
            SELECT id, at, 'incident' AS source, kind, person_key AS person, actor, details,
                corrects, NULL::text AS alert_id, position
            FROM incident_timeline WHERE organisation_id = $1 AND incident_number = $2
            UNION ALL
            SELECT NULL, t.at, 'alert', t.kind, t.person_key, t.details->>'actor', t.details,
                NULL, t.alert_id, t.id
            FROM alert_timeline t JOIN alerts a ON a.id = t.alert_id
            WHERE a.organisation_id = $1 AND a.id = $3
         ) AS entries
         ORDER BY at, source, position",
    )
    .bind(&actor.organisation_id)
    .bind(incident.number)
    // Empty when the actor cannot see the alert, so none of its entries come along.
    .bind(&incident.from_alert)
    .fetch_all(connection)
    .await?;
    if incident.from_alert.is_none() {
        for entry in &mut entries {
            if let Some(details) = entry.details.as_object_mut() {
                details.remove("from_alert");
            }
        }
    }
    Ok(entries)
}

/// The number of a new incident. Declarations in one organisation wait for each other
/// here, so numbers are unique and two cannot both open an incident for one alert.
pub(super) async fn next_number(
    connection: &mut PgConnection,
    actor: &Actor,
) -> Result<Number, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO incident_numbers AS n (organisation_id, last) VALUES ($1, 1)
         ON CONFLICT (organisation_id) DO UPDATE SET last = n.last + 1
         RETURNING last",
    )
    .bind(&actor.organisation_id)
    .fetch_one(connection)
    .await
}

/// The service and the id of the workspace of an alert that the actor can see.
pub(super) async fn alert(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    let found: Option<(String, String)> = sqlx::query_as(
        "SELECT service, workspace_id FROM alerts WHERE organisation_id = $1 AND id = $2",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .fetch_optional(connection)
    .await?;
    Ok(found.filter(|(_, workspace_id)| actor.may_read(Some(workspace_id))))
}

/// The open incident of an alert and the id of its workspace. Also one that the actor
/// cannot see.
pub(super) async fn open_for_alert(
    connection: &mut PgConnection,
    actor: &Actor,
    alert_id: &str,
) -> Result<Option<(Number, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT number, workspace_id FROM incidents
         WHERE organisation_id = $1 AND from_alert = $2 AND status <> 'resolved'",
    )
    .bind(&actor.organisation_id)
    .bind(alert_id)
    .fetch_optional(connection)
    .await
}

/// `from_alert` is the id of an alert in the same workspace.
#[expect(clippy::too_many_arguments, reason = "every one of them is a column")]
pub(super) async fn insert(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    number: Number,
    new: &Declaration,
    from_alert: Option<&str>,
    declared_by: &Person,
    now: DateTime<Utc>,
) -> Result<ChangeableIncident, sqlx::Error> {
    sqlx::query(
        "INSERT INTO incidents
            (organisation_id, number, title, severity, status, services, from_alert, declared_at,
             declared_by, declared_actor, workspace_id)
         VALUES ($1, $2, $3, $4, 'investigating', $5, $6, $7, $8, $9, $10)",
    )
    .bind(&actor.organisation_id)
    .bind(number)
    .bind(&new.title)
    .bind(new.severity)
    .bind(new.services.as_slice())
    .bind(from_alert)
    .bind(now)
    .bind(declared_by)
    .bind(actor.kind.as_str())
    .bind(workspace.id())
    .execute(connection)
    .await?;
    Ok(ChangeableIncident::within(workspace, number))
}

/// Holds the incident until the transaction ends, so that its changes and
/// entries happen one at a time.
pub(super) async fn lock(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<(ChangeableIncident, Incident), ApiError> {
    let number = Number::parse(key).ok_or_else(|| unknown(key))?;
    sqlx::query("SELECT 1 FROM incidents WHERE organisation_id = $1 AND number = $2 FOR UPDATE")
        .bind(&actor.organisation_id)
        .bind(number)
        .execute(&mut *connection)
        .await?;
    // Read after the lock, so that it includes what we waited for.
    let incident = find(connection, actor, key).await?;
    let workspace = actor.changeable_workspace(Some(&incident.workspace_id))?;
    Ok((ChangeableIncident::within(&workspace, number), incident))
}

pub(super) async fn save_status(
    connection: &mut PgConnection,
    actor: &Actor,
    incident: &ChangeableIncident,
    status: Status,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE incidents SET status = $3, resolved_at = $4, version = version + 1
         WHERE organisation_id = $1 AND number = $2",
    )
    .bind(&actor.organisation_id)
    .bind(incident.number)
    .bind(status.as_str())
    .bind((status == Status::Resolved).then_some(now))
    .execute(connection)
    .await?;
    Ok(())
}

/// For a change that is not in the row of the incident itself.
pub(super) async fn raise_version(
    connection: &mut PgConnection,
    actor: &Actor,
    incident: &ChangeableIncident,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE incidents SET version = version + 1 WHERE organisation_id = $1 AND number = $2",
    )
    .bind(&actor.organisation_id)
    .bind(incident.number)
    .execute(connection)
    .await?;
    Ok(())
}

pub(super) async fn save_role(
    connection: &mut PgConnection,
    actor: &Actor,
    incident: &ChangeableIncident,
    role: Role,
    person: &Person,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO incident_roles (organisation_id, incident_number, role, person_key)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (organisation_id, incident_number, role)
         DO UPDATE SET person_key = excluded.person_key",
    )
    .bind(&actor.organisation_id)
    .bind(incident.number)
    .bind(role.as_str())
    .bind(person)
    .execute(connection)
    .await?;
    Ok(())
}

pub(super) async fn clear_role(
    connection: &mut PgConnection,
    actor: &Actor,
    incident: &ChangeableIncident,
    role: Role,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM incident_roles
         WHERE organisation_id = $1 AND incident_number = $2 AND role = $3",
    )
    .bind(&actor.organisation_id)
    .bind(incident.number)
    .bind(role.as_str())
    .execute(connection)
    .await?;
    Ok(())
}

pub(super) async fn add_follow_up(
    connection: &mut PgConnection,
    actor: &Actor,
    incident: &ChangeableIncident,
    text: &FollowUpText,
    now: DateTime<Utc>,
) -> Result<FollowUp, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO incident_follow_ups
            (organisation_id, incident_number, number, text, created_at)
         SELECT $1, $2, coalesce(max(number), 0) + 1, $3, $4 FROM incident_follow_ups
         WHERE organisation_id = $1 AND incident_number = $2
         RETURNING number AS id, text, created_at, done_at, done_by",
    )
    .bind(&actor.organisation_id)
    .bind(incident.number)
    .bind(text)
    .bind(now)
    .fetch_one(connection)
    .await
}

/// `id` is as it was asked.
pub(super) async fn find_follow_up(
    connection: &mut PgConnection,
    actor: &Actor,
    incident: &ChangeableIncident,
    id: &str,
) -> Result<Option<FollowUp>, sqlx::Error> {
    let all = follow_ups(connection, actor, incident.number).await?;
    Ok(all.into_iter().find(|item| item.id.to_string() == id))
}

/// Ticks a follow-up off, or back without `done`: who did it and when.
pub(super) async fn tick_follow_up(
    connection: &mut PgConnection,
    actor: &Actor,
    incident: &ChangeableIncident,
    follow_up: &FollowUp,
    done: Option<(&Person, DateTime<Utc>)>,
) -> Result<FollowUp, sqlx::Error> {
    sqlx::query_as(
        "UPDATE incident_follow_ups SET done_at = $4, done_by = $5
         WHERE organisation_id = $1 AND incident_number = $2 AND number = $3
         RETURNING number AS id, text, created_at, done_at, done_by",
    )
    .bind(&actor.organisation_id)
    .bind(incident.number)
    .bind(follow_up.id)
    .bind(done.map(|(_, at)| at))
    .bind(done.map(|(person, _)| person))
    .fetch_one(connection)
    .await
}

/// Whether the incident has an entry with this id.
pub(super) async fn has_entry(
    connection: &mut PgConnection,
    actor: &Actor,
    incident: &ChangeableIncident,
    id: &str,
) -> Result<bool, sqlx::Error> {
    let found: Option<i32> = sqlx::query_scalar(
        "SELECT 1 FROM incident_timeline
         WHERE organisation_id = $1 AND incident_number = $2 AND id = $3",
    )
    .bind(&actor.organisation_id)
    .bind(incident.number)
    .bind(id)
    .fetch_optional(connection)
    .await?;
    Ok(found.is_some())
}

/// An entry by the actor.
pub(super) struct NewEntry<'a> {
    pub at: DateTime<Utc>,
    pub kind: EntryKind,
    pub details: Value,
    /// The id of the older entry that this one corrects, see [`has_entry`].
    pub corrects: Option<&'a str>,
}

pub(super) async fn add_entry(
    connection: &mut PgConnection,
    actor: &Actor,
    incident: &ChangeableIncident,
    new: NewEntry<'_>,
) -> Result<Entry, ApiError> {
    let entry = sqlx::query_as(
        "INSERT INTO incident_timeline
            (id, organisation_id, incident_number, at, kind, person_key, actor, details, corrects)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         RETURNING id, at, 'incident' AS source, kind, person_key AS person, actor, details,
            corrects, NULL::text AS alert_id",
    )
    .bind(id::new("ent"))
    .bind(&actor.organisation_id)
    .bind(incident.number)
    .bind(new.at)
    .bind(new.kind.as_str())
    .bind(actor.person()?)
    .bind(actor.kind.as_str())
    .bind(new.details)
    .bind(new.corrects)
    .fetch_one(connection)
    .await?;
    Ok(entry)
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no incident {key}"),
        "Find the key with GET /v1/incidents",
    )
}
