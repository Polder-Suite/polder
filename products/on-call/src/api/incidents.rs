//! Incidents. The pager does not know about them: nothing here writes to or
//! locks a table of alerts, and declaring one does not stop any paging.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{
    audit,
    auth::{Actor, ActorKind},
    error::ApiError,
    http::{Body, Query, check_version, etag},
    id, people, workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::alerts::Page;
use crate::incident::{self, Line, Part, Postmortem, Status};

const ROLES: [&str; 3] = ["lead", "investigator", "communication"];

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
    number: i32,
    workspace: String,
    workspace_id: String,
    alert_workspace_id: Option<String>,
    title: String,
    severity: i16,
    status: String,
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
pub struct Incident {
    pub key: String,
    /// The key of its workspace.
    pub workspace: String,
    pub title: String,
    pub severity: i16,
    pub status: String,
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
    version: i32,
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
            key: key_of(row.number),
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
            version: row.version,
            workspace_id: row.workspace_id,
        }
    }
}

/// An incident with what belongs to it.
#[derive(Serialize)]
pub struct Detail {
    #[serde(flatten)]
    pub incident: Incident,
    pub alerts: Vec<LinkedAlert>,
    pub follow_ups: Vec<FollowUp>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct LinkedAlert {
    pub id: String,
    pub service: String,
    pub title: String,
    pub status: String,
    pub severity: i16,
    pub acknowledged_by: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct FollowUp {
    /// Counts from 1 in the incident.
    pub id: i32,
    pub text: String,
    pub created_at: DateTime<Utc>,
    pub done_at: Option<DateTime<Utc>>,
    pub done_by: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Entry {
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declare {
    title: String,
    severity: i64,
    #[serde(default)]
    services: Vec<String>,
    from_alert: Option<String>,
    /// The key of a workspace. From an alert it is that of the alert, and naming another
    /// one is refused. Without an alert, left out is the only one you can change.
    workspace: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub text: String,
    pub status: Option<String>,
    /// `internal`, the default, or `public`.
    pub audience: Option<String>,
    /// The id of an entry of this incident that was wrong.
    pub corrects: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolve {
    text: String,
    audience: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// Null takes the role away, which is not possible for the lead.
    person: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewFollowUp {
    pub text: String,
}

#[derive(Deserialize, Default)]
pub struct Filter {
    /// `open` for every status but `resolved`, or one status.
    pub status: Option<String>,
    pub service: Option<String>,
    /// The key of a workspace.
    pub workspace: Option<String>,
    /// Only those declared from this alert.
    pub alert: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Incident>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

/// Newest first. The cursor is the key of the last one.
pub async fn find(
    pool: &PgPool,
    actor: &Actor,
    filter: Filter,
) -> Result<Page<Incident>, ApiError> {
    actor.require("incidents:read")?;
    let statuses: Vec<&str> = match filter.status.as_deref() {
        None => Status::ALL.map(Status::as_str).to_vec(),
        Some("open") => vec!["investigating", "fixing", "monitoring"],
        Some(status) => vec![
            Status::parse(status)
                .ok_or_else(|| {
                    ApiError::invalid(
                        format!("There is no status {status:?}"),
                        "Use open, investigating, fixing, monitoring or resolved",
                    )
                })?
                .as_str(),
        ],
    };
    let before = match &filter.cursor {
        None => None,
        Some(cursor) => Some(number_of(cursor).ok_or_else(|| {
            ApiError::invalid("The cursor is not valid", "Send next_cursor as you got it")
        })?),
    };
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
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
    .bind(filter.service)
    .bind(filter.alert)
    .bind(before)
    .bind(limit + 1)
    .bind(workspace)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    let more = rows.len() as i64 > limit;
    let items: Vec<Incident> = rows
        .into_iter()
        .take(limit as usize)
        .map(|row| Incident::seen_by(row, actor))
        .collect();
    let next_cursor = items.last().filter(|_| more).map(|i| i.key.clone());
    Ok(Page { items, next_cursor })
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let detail = one(&pool, &actor, &key).await?;
    Ok((etag(detail.incident.version), Json(detail)))
}

pub async fn one(pool: &PgPool, actor: &Actor, key: &str) -> Result<Detail, ApiError> {
    actor.require("incidents:read")?;
    let mut connection = pool.acquire().await?;
    detail(&mut connection, actor, key).await
}

async fn detail(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Detail, ApiError> {
    let incident = read(connection, actor, key).await?;
    let number = number_of(key).ok_or_else(|| unknown(key))?;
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
    let follow_ups = follow_ups(connection, actor, number).await?;
    Ok(Detail {
        incident,
        alerts,
        follow_ups,
    })
}

async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Incident, ApiError> {
    let number = number_of(key).ok_or_else(|| unknown(key))?;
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

async fn follow_ups(
    connection: &mut PgConnection,
    actor: &Actor,
    number: i32,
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

pub async fn declare(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(new): Body<Declare>,
) -> Result<impl IntoResponse, ApiError> {
    let detail = open(&pool, &actor, new).await?;
    Ok((
        StatusCode::CREATED,
        etag(detail.incident.version),
        Json(detail),
    ))
}

pub async fn open(pool: &PgPool, actor: &Actor, new: Declare) -> Result<Detail, ApiError> {
    actor.require("incidents:write")?;
    if new.from_alert.is_some() {
        actor.require("alerts:read")?;
    }
    let person = actor.person()?;
    let title = required("title", &new.title, 200)?;
    let severity = match new.severity {
        1..=4 => new.severity as i16,
        _ => {
            return Err(ApiError::invalid(
                "The severity must be 1, 2, 3 or 4",
                "Send 1 for the most serious and 4 for the least",
            ));
        }
    };
    if severity == 1 {
        refuse_agent(
            actor,
            "An agent cannot declare a severity 1 incident",
            "Ask the person you act for to declare it, or declare severity 2 to 4",
        )?;
    }
    let mut services = Vec::new();
    for service in &new.services {
        add_service(&mut services, required("service", service, 200)?);
    }

    let mut transaction = pool.begin().await?;
    // Declarations in one organisation wait for each other here, so numbers are
    // unique and two cannot both open an incident for one alert.
    let number: i32 = sqlx::query_scalar(
        "INSERT INTO incident_numbers AS n (organisation_id, last) VALUES ($1, 1)
         ON CONFLICT (organisation_id) DO UPDATE SET last = n.last + 1
         RETURNING last",
    )
    .bind(&actor.organisation_id)
    .fetch_one(&mut *transaction)
    .await?;
    // After the lock, so that the entries sort in the order they were written.
    let now = Utc::now();
    let asked = match &new.workspace {
        None => None,
        Some(key) => Some(workspaces::find(&mut transaction, actor, key).await?),
    };
    let mut of_the_alert = None;
    if let Some(alert_id) = &new.from_alert {
        // Without a lock: the pager must never wait for this.
        let (service, of_alert): (String, String) = sqlx::query_as(
            "SELECT service, workspace_id FROM alerts WHERE organisation_id = $1 AND id = $2",
        )
        .bind(&actor.organisation_id)
        .bind(alert_id)
        .fetch_optional(&mut *transaction)
        .await?
        .filter(|(_, of_alert): &(String, String)| actor.may_read(Some(of_alert)))
        .ok_or_else(|| {
            ApiError::not_found(
                format!("There is no alert {alert_id}"),
                "Find the id with GET /v1/alerts, or leave from_alert out",
            )
        })?;
        add_service(&mut services, service);
        if asked.as_ref().is_some_and(|asked| asked.id != of_alert) {
            return Err(ApiError::conflict(
                "other_workspace",
                "An incident is in the workspace of its alert",
                "Leave out workspace",
            ));
        }
        of_the_alert = Some(of_alert);
        let existing: Option<(i32, String)> = sqlx::query_as(
            "SELECT number, workspace_id FROM incidents
             WHERE organisation_id = $1 AND from_alert = $2 AND status <> 'resolved'",
        )
        .bind(&actor.organisation_id)
        .bind(alert_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some((existing, at)) = existing {
            // One that cannot be seen is not named.
            if !actor.may_read(Some(&at)) {
                return Err(ApiError::conflict(
                    "incident_exists",
                    "An incident is already open for this alert",
                    "Ask someone who can see it",
                ));
            }
            let existing = key_of(existing);
            return Err(ApiError::conflict(
                "incident_exists",
                format!("{existing} is already open for this alert"),
                format!("Add to it with POST /v1/incidents/{existing}/updates"),
            ));
        }
    }
    let workspace = match of_the_alert {
        // Also an archived one: nothing may keep an incident from being handled.
        Some(of_alert) => of_alert,
        None => {
            let key = asked.as_ref().map(|asked| asked.key.as_str());
            workspaces::for_new(&mut transaction, actor, key).await?.id
        }
    };
    actor.require_change(Some(&workspace))?;
    sqlx::query(
        "INSERT INTO incidents
            (organisation_id, number, title, severity, status, services, from_alert, declared_at,
             declared_by, declared_actor, workspace_id)
         VALUES ($1, $2, $3, $4, 'investigating', $5, $6, $7, $8, $9, $10)",
    )
    .bind(&actor.organisation_id)
    .bind(number)
    .bind(&title)
    .bind(severity)
    .bind(&services)
    .bind(&new.from_alert)
    .bind(now)
    .bind(person)
    .bind(actor.kind.as_str())
    .bind(&workspace)
    .execute(&mut *transaction)
    .await?;
    save_role(&mut transaction, actor, number, "lead", person).await?;
    let details = json!({
        "title": title,
        "severity": severity,
        "services": services,
        "from_alert": new.from_alert,
    });
    add_entry(
        &mut transaction,
        actor,
        number,
        now,
        "declared",
        details,
        None,
    )
    .await?;
    let key = key_of(number);
    audit::record(
        &mut transaction,
        actor,
        "incident.declared",
        &key,
        json!({ "severity": severity }),
    )
    .await?;
    let detail = detail(&mut transaction, actor, &key).await?;
    transaction.commit().await?;
    Ok(detail)
}

pub async fn post_update(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<Update>,
) -> Result<impl IntoResponse, ApiError> {
    let entry = update(&pool, &actor, &key, &headers, new).await?;
    Ok((StatusCode::CREATED, Json(entry)))
}

pub async fn resolve(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(body): Body<Resolve>,
) -> Result<impl IntoResponse, ApiError> {
    let new = Update {
        text: body.text,
        status: Some(Status::Resolved.as_str().to_owned()),
        audience: body.audience,
        corrects: None,
    };
    update(&pool, &actor, &key, &headers, new).await?;
    // Not `one`: resolving needs only the permission to write.
    let mut connection = pool.acquire().await?;
    let detail = detail(&mut connection, &actor, &key).await?;
    Ok((etag(detail.incident.version), Json(detail)))
}

/// Adds an update, the only way the status moves.
pub async fn update(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    headers: &HeaderMap,
    new: Update,
) -> Result<Entry, ApiError> {
    actor.require("incidents:write")?;
    actor.person()?;
    let text = required("text", &new.text, 10_000)?;
    let audience = match new.audience.as_deref() {
        None | Some("internal") => "internal",
        Some("public") => "public",
        Some(audience) => {
            return Err(ApiError::invalid(
                format!("There is no audience {audience:?}"),
                "Use internal or public",
            ));
        }
    };
    if audience == "public" {
        refuse_agent(
            actor,
            "An agent cannot post a public update",
            "Post it with the audience internal, and ask the person you act for to publish it",
        )?;
    }
    let asked = match new.status.as_deref() {
        None => None,
        Some(status) => Some(Status::parse(status).ok_or_else(|| {
            ApiError::invalid(
                format!("There is no status {status:?}"),
                "Use investigating, fixing, monitoring or resolved, or leave status out",
            )
        })?),
    };
    if asked == Some(Status::Resolved) {
        refuse_agent(
            actor,
            "An agent cannot end an incident",
            "Post the update without a status, and ask the person you act for to resolve it",
        )?;
    }

    let mut transaction = pool.begin().await?;
    let (number, incident) = lock(&mut transaction, actor, key).await?;
    // After the lock, so that the entries sort in the order they were written.
    let now = Utc::now();
    check_version(headers, Some(incident.version))?;
    let current = Status::parse(&incident.status)
        .ok_or_else(|| ApiError::internal("an incident has an unknown status"))?;
    let change = incident::change(current, asked).map_err(|_| {
        ApiError::conflict(
            "incident_resolved",
            format!("{key} is already resolved"),
            "Send the update without a status. It stays in the timeline.",
        )
    })?;
    if let Some(corrects) = &new.corrects {
        let found: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM incident_timeline
             WHERE organisation_id = $1 AND incident_number = $2 AND id = $3",
        )
        .bind(&actor.organisation_id)
        .bind(number)
        .bind(corrects)
        .fetch_optional(&mut *transaction)
        .await?;
        if found.is_none() {
            return Err(ApiError::invalid(
                format!("{key} has no entry {corrects}"),
                format!("Find the id with GET /v1/incidents/{key}/timeline"),
            ));
        }
    }
    let mut details = json!({ "text": text, "audience": audience });
    if let Some(status) = change {
        details["status"] = json!(status.as_str());
        details["from_status"] = json!(current.as_str());
        sqlx::query(
            "UPDATE incidents SET status = $3, resolved_at = $4, version = version + 1
             WHERE organisation_id = $1 AND number = $2",
        )
        .bind(&actor.organisation_id)
        .bind(number)
        .bind(status.as_str())
        .bind((status == Status::Resolved).then_some(now))
        .execute(&mut *transaction)
        .await?;
    }
    let entry = add_entry(
        &mut transaction,
        actor,
        number,
        now,
        "update",
        details,
        new.corrects,
    )
    .await?;
    audit::record(
        &mut transaction,
        actor,
        "incident.updated",
        key,
        json!({ "audience": audience, "status": change.map(Status::as_str) }),
    )
    .await?;
    transaction.commit().await?;
    Ok(entry)
}

pub async fn put_role(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((key, role)): Path<(String, String)>,
    headers: HeaderMap,
    Body(body): Body<Role>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("incidents:write")?;
    refuse_agent(
        &actor,
        "An agent cannot give someone a role",
        "Ask the person you act for to do it",
    )?;
    actor.person()?;
    let role = ROLES
        .into_iter()
        .find(|known| *known == role)
        .ok_or_else(|| {
            ApiError::not_found(
                format!("There is no role {role:?}"),
                "Use lead, investigator or communication",
            )
        })?;
    if role == "lead" && body.person.is_none() {
        return Err(ApiError::invalid(
            "An incident always has a lead",
            "Send the key of the new lead",
        ));
    }
    let mut transaction = pool.begin().await?;
    let (number, incident) = lock(&mut transaction, &actor, &key).await?;
    // After the lock, so that the entries sort in the order they were written.
    let now = Utc::now();
    check_version(&headers, Some(incident.version))?;
    if let Some(person) = &body.person {
        people::check_people(
            &mut transaction,
            &actor.organisation_id,
            std::slice::from_ref(person),
        )
        .await?;
    }
    let previous = match role {
        "lead" => incident.lead,
        "investigator" => incident.investigator,
        _ => incident.communication,
    };
    if previous != body.person {
        match &body.person {
            Some(person) => save_role(&mut transaction, &actor, number, role, person).await?,
            None => {
                sqlx::query(
                    "DELETE FROM incident_roles
                     WHERE organisation_id = $1 AND incident_number = $2 AND role = $3",
                )
                .bind(&actor.organisation_id)
                .bind(number)
                .bind(role)
                .execute(&mut *transaction)
                .await?;
            }
        }
        sqlx::query(
            "UPDATE incidents SET version = version + 1 WHERE organisation_id = $1 AND number = $2",
        )
        .bind(&actor.organisation_id)
        .bind(number)
        .execute(&mut *transaction)
        .await?;
        let details = json!({ "role": role, "person": body.person, "previous": previous });
        add_entry(
            &mut transaction,
            &actor,
            number,
            now,
            "role",
            details.clone(),
            None,
        )
        .await?;
        audit::record(&mut transaction, &actor, "incident.role", &key, details).await?;
    }
    let detail = detail(&mut transaction, &actor, &key).await?;
    transaction.commit().await?;
    Ok((etag(detail.incident.version), Json(detail)))
}

async fn save_role(
    connection: &mut PgConnection,
    actor: &Actor,
    number: i32,
    role: &str,
    person: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO incident_roles (organisation_id, incident_number, role, person_key)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (organisation_id, incident_number, role)
         DO UPDATE SET person_key = excluded.person_key",
    )
    .bind(&actor.organisation_id)
    .bind(number)
    .bind(role)
    .bind(person)
    .execute(connection)
    .await?;
    Ok(())
}

pub async fn post_follow_up(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewFollowUp>,
) -> Result<impl IntoResponse, ApiError> {
    let follow_up = add_follow_up(&pool, &actor, &key, new).await?;
    Ok((StatusCode::CREATED, Json(follow_up)))
}

pub async fn add_follow_up(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    new: NewFollowUp,
) -> Result<FollowUp, ApiError> {
    actor.require("incidents:write")?;
    actor.person()?;
    let text = required("text", &new.text, 500)?;
    let mut transaction = pool.begin().await?;
    let (number, _) = lock(&mut transaction, actor, key).await?;
    // After the lock, so that the entries sort in the order they were written.
    let now = Utc::now();
    let follow_up: FollowUp = sqlx::query_as(
        "INSERT INTO incident_follow_ups
            (organisation_id, incident_number, number, text, created_at)
         SELECT $1, $2, coalesce(max(number), 0) + 1, $3, $4 FROM incident_follow_ups
         WHERE organisation_id = $1 AND incident_number = $2
         RETURNING number AS id, text, created_at, done_at, done_by",
    )
    .bind(&actor.organisation_id)
    .bind(number)
    .bind(&text)
    .bind(now)
    .fetch_one(&mut *transaction)
    .await?;
    let details = json!({ "follow_up": follow_up.id, "text": text });
    add_entry(
        &mut transaction,
        actor,
        number,
        now,
        "follow_up",
        details,
        None,
    )
    .await?;
    audit::record(
        &mut transaction,
        actor,
        "incident.follow_up",
        key,
        json!({ "follow_up": follow_up.id }),
    )
    .await?;
    transaction.commit().await?;
    Ok(follow_up)
}

pub async fn finish_follow_up(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((key, follow_up)): Path<(String, String)>,
) -> Result<Json<FollowUp>, ApiError> {
    tick(&pool, &actor, &key, &follow_up, true).await.map(Json)
}

pub async fn reopen_follow_up(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((key, follow_up)): Path<(String, String)>,
) -> Result<Json<FollowUp>, ApiError> {
    tick(&pool, &actor, &key, &follow_up, false).await.map(Json)
}

/// Ticks a follow-up off, or back. Doing it twice changes nothing.
async fn tick(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    follow_up: &str,
    done: bool,
) -> Result<FollowUp, ApiError> {
    actor.require("incidents:write")?;
    let person = actor.person()?;
    let mut transaction = pool.begin().await?;
    let (number, _) = lock(&mut transaction, actor, key).await?;
    // After the lock, so that the entries sort in the order they were written.
    let now = Utc::now();
    let found = follow_ups(&mut transaction, actor, number)
        .await?
        .into_iter()
        .find(|item| item.id.to_string() == follow_up)
        .ok_or_else(|| {
            ApiError::not_found(
                format!("{key} has no follow-up {follow_up}"),
                format!("Find the id with GET /v1/incidents/{key}"),
            )
        })?;
    if found.done_at.is_some() == done {
        return Ok(found);
    }
    let changed: FollowUp = sqlx::query_as(
        "UPDATE incident_follow_ups SET done_at = $4, done_by = $5
         WHERE organisation_id = $1 AND incident_number = $2 AND number = $3
         RETURNING number AS id, text, created_at, done_at, done_by",
    )
    .bind(&actor.organisation_id)
    .bind(number)
    .bind(found.id)
    .bind(done.then_some(now))
    .bind(done.then_some(person))
    .fetch_one(&mut *transaction)
    .await?;
    let kind = if done {
        "follow_up_done"
    } else {
        "follow_up_reopened"
    };
    let details = json!({ "follow_up": changed.id, "text": changed.text });
    add_entry(&mut transaction, actor, number, now, kind, details, None).await?;
    audit::record(
        &mut transaction,
        actor,
        &format!("incident.{kind}"),
        key,
        json!({ "follow_up": changed.id }),
    )
    .await?;
    transaction.commit().await?;
    Ok(changed)
}

pub async fn get_timeline(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Page<Entry>>, ApiError> {
    let items = timeline(&pool, &actor, &key).await?;
    Ok(Json(Page {
        items,
        next_cursor: None,
    }))
}

/// The entries of the incident, and those of its alert, in order. The alert's
/// entries are read from the pager's own timeline and not stored again.
pub async fn timeline(pool: &PgPool, actor: &Actor, key: &str) -> Result<Vec<Entry>, ApiError> {
    actor.require("incidents:read")?;
    let mut connection = pool.acquire().await?;
    let incident = read(&mut connection, actor, key).await?;
    let number = number_of(key).ok_or_else(|| unknown(key))?;
    entries(&mut connection, actor, number, incident.from_alert).await
}

async fn entries(
    connection: &mut PgConnection,
    actor: &Actor,
    number: i32,
    from_alert: Option<String>,
) -> Result<Vec<Entry>, ApiError> {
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
    .bind(number)
    // Empty when the actor cannot see the alert, so none of its entries come along.
    .bind(&from_alert)
    .fetch_all(connection)
    .await?;
    if from_alert.is_none() {
        for entry in &mut entries {
            if let Some(details) = entry.details.as_object_mut() {
                details.remove("from_alert");
            }
        }
    }
    Ok(entries)
}

#[derive(Serialize)]
pub struct Draft {
    key: String,
    markdown: String,
}

pub async fn get_postmortem(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Draft>, ApiError> {
    actor.require("incidents:read")?;
    let mut connection = pool.acquire().await?;
    let Detail {
        incident,
        follow_ups,
        ..
    } = detail(&mut connection, &actor, &key).await?;
    let number = number_of(&key).ok_or_else(|| unknown(&key))?;
    let entries = entries(&mut connection, &actor, number, incident.from_alert).await?;
    let names: Vec<(String, String)> =
        sqlx::query_as("SELECT key, name FROM people WHERE organisation_id = $1")
            .bind(&actor.organisation_id)
            .fetch_all(&mut *connection)
            .await?;
    let name = |person: &str| {
        names
            .iter()
            .find(|(key, _)| key == person)
            .map_or_else(|| person.to_owned(), |(_, name)| name.clone())
    };
    let status = Status::parse(&incident.status)
        .ok_or_else(|| ApiError::internal("an incident has an unknown status"))?;
    let draft = Postmortem {
        key: incident.key.clone(),
        title: incident.title,
        severity: incident.severity,
        status,
        services: incident.services,
        lead: incident.lead.as_deref().map(name),
        investigator: incident.investigator.as_deref().map(name),
        communication: incident.communication.as_deref().map(name),
        declared_at: incident.declared_at,
        resolved_at: incident.resolved_at,
        timeline: entries.iter().map(|e| line(e, &entries, &name)).collect(),
        follow_ups: follow_ups
            .into_iter()
            .map(|item| incident::FollowUp {
                done: item.done_at.is_some(),
                text: item.text,
            })
            .collect(),
    };
    Ok(Json(Draft {
        markdown: incident::postmortem(&draft),
        key: incident.key,
    }))
}

/// One entry as a sentence of the postmortem.
fn line(entry: &Entry, all: &[Entry], name: &impl Fn(&str) -> String) -> Line {
    use Part::{Number, Ours, Theirs, Time};

    let detail = |field: &str| entry.details[field].as_str().unwrap_or_default().to_owned();
    let number = |field: &str| Number(entry.details[field].as_i64().unwrap_or_default());
    let who = || {
        let mut parts = Vec::new();
        match &entry.person {
            Some(person) if entry.actor.as_deref() == Some("agent") => {
                parts.extend([Ours("An agent for "), Theirs(name(person))]);
            }
            Some(person) => parts.push(Theirs(name(person))),
            None => parts.push(Ours("Someone")),
        }
        parts
    };
    let mut text = None;
    let what = match (entry.source.as_str(), entry.kind.as_str()) {
        ("alert", "triggered") => vec![Ours("The alert came in.")],
        ("alert", "page_queued") => {
            let mut what = vec![Ours("A page for ")];
            what.extend(who());
            what.extend([
                Ours(" was queued (step "),
                number("step"),
                Ours("). Nothing was sent."),
            ]);
            what
        }
        ("alert", "nobody_on_call") => vec![
            Ours("Step "),
            number("step"),
            Ours(" reached nobody, because nobody was on call."),
        ],
        ("alert", "acknowledged") => {
            let mut what = who();
            what.push(Ours(" acknowledged the alert."));
            what
        }
        ("alert", "escalated") => {
            let mut what = who();
            what.push(Ours(" asked to page the next person."));
            what
        }
        ("alert", "resolved") if entry.person.is_none() => {
            vec![Ours("The monitoring tool reported that the alert is over.")]
        }
        ("alert", "resolved") => {
            let mut what = who();
            what.push(Ours(" resolved the alert."));
            what
        }
        (_, "declared") => {
            let mut what = who();
            what.extend([
                Ours(" declared the incident as SEV "),
                number("severity"),
                Ours("."),
            ]);
            what
        }
        (_, "update") => {
            text = Some(detail("text"));
            let mut what = who();
            what.push(match detail("audience").as_str() {
                "public" => Ours(" wrote a public update (sent nowhere)"),
                _ => Ours(" wrote an update"),
            });
            if let Some(status) = Status::parse(&detail("status")) {
                what.extend([Ours(" and set the status to "), Ours(status.as_str())]);
            }
            let corrected = entry
                .corrects
                .as_ref()
                .and_then(|id| all.iter().find(|other| other.id.as_ref() == Some(id)));
            if let Some(corrected) = corrected {
                what.extend([Ours(", correcting the entry of "), Time(corrected.at)]);
            }
            what.push(Ours(":"));
            what
        }
        (_, "role") => {
            let mut what = who();
            let role = ROLES
                .into_iter()
                .find(|role| *role == detail("role"))
                .unwrap_or("a role");
            match entry.details["person"].as_str() {
                Some(person) => {
                    what.extend([Ours(" made "), Theirs(name(person)), Ours(" "), Ours(role)]);
                }
                None => what.extend([Ours(" left the role of "), Ours(role), Ours(" empty")]),
            }
            what.push(Ours("."));
            what
        }
        (_, kind) => {
            text = Some(detail("text"));
            let mut what = who();
            what.push(match kind {
                "follow_up" => Ours(" added a follow-up:"),
                "follow_up_done" => Ours(" ticked off a follow-up:"),
                "follow_up_reopened" => Ours(" opened a follow-up again:"),
                _ => Ours(" changed something."),
            });
            what
        }
    };
    Line {
        at: entry.at,
        what,
        text,
    }
}

/// Holds the incident until the transaction ends, so that its changes and
/// entries happen one at a time.
async fn lock(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<(i32, Incident), ApiError> {
    let number = number_of(key).ok_or_else(|| unknown(key))?;
    sqlx::query("SELECT 1 FROM incidents WHERE organisation_id = $1 AND number = $2 FOR UPDATE")
        .bind(&actor.organisation_id)
        .bind(number)
        .execute(&mut *connection)
        .await?;
    // Read after the lock, so that it includes what we waited for.
    let incident = read(connection, actor, key).await?;
    actor.require_change(Some(&incident.workspace_id))?;
    Ok((number, incident))
}

async fn add_entry(
    connection: &mut PgConnection,
    actor: &Actor,
    number: i32,
    at: DateTime<Utc>,
    kind: &str,
    details: Value,
    corrects: Option<String>,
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
    .bind(number)
    .bind(at)
    .bind(kind)
    .bind(actor.person()?)
    .bind(actor.kind.as_str())
    .bind(details)
    .bind(corrects)
    .fetch_one(connection)
    .await?;
    Ok(entry)
}

/// Like [`Actor::refuse_agent`], with what to do instead.
fn refuse_agent(actor: &Actor, title: &str, fix: &str) -> Result<(), ApiError> {
    if actor.kind == ActorKind::Agent {
        return Err(ApiError::forbidden("agent_not_allowed", title, fix));
    }
    Ok(())
}

fn required(what: &str, text: &str, max: usize) -> Result<String, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::invalid(
            format!("The {what} is empty"),
            format!("Send a {what}"),
        ));
    }
    if text.chars().count() > max {
        return Err(ApiError::invalid(
            format!("The {what} is longer than {max} characters"),
            "Make it shorter",
        ));
    }
    Ok(text.to_owned())
}

fn add_service(services: &mut Vec<String>, service: String) {
    if !services.contains(&service) {
        services.push(service);
    }
}

fn key_of(number: i32) -> String {
    format!("INC-{number}")
}

/// Only the exact form that [`key_of`] writes.
fn number_of(key: &str) -> Option<i32> {
    let number = key.strip_prefix("INC-")?.parse().ok()?;
    (number > 0 && key_of(number) == key).then_some(number)
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no incident {key}"),
        "Find the key with GET /v1/incidents",
    )
}
