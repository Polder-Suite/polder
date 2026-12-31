use axum::{
    Json,
    extract::{Path, State},
};
use chrono::{DateTime, Utc};
use polder_core::{audit, auth::Actor, error::ApiError, http::Query, workspaces};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, types::Json as Jsonb};

use crate::escalation::{Position, Step, run_next_now};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Alert {
    pub id: String,
    /// The key of its workspace. Empty only for someone who was paged and cannot see it.
    pub workspace: Option<String>,
    #[serde(skip)]
    pub workspace_id: String,
    pub service: String,
    pub status: String,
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

/// Every column, and the key of the workspace.
macro_rules! alert {
    () => {
        "*, (SELECT key FROM workspaces w WHERE w.id = alerts.workspace_id) AS workspace"
    };
}

#[derive(Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize)]
pub struct Filter {
    /// `triggered`, `acknowledged`, `resolved`, or `open` for the first two.
    pub status: Option<String>,
    pub service: Option<String>,
    /// The key of a workspace. What the actor was paged for in a workspace that they
    /// cannot see is included too, because no list of theirs would have it.
    pub workspace: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Alert>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

pub async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Alert>, ApiError> {
    actor.require("alerts:read")?;
    let statuses: Vec<String> = match filter.status.as_deref() {
        None => vec!["triggered", "acknowledged", "resolved"],
        Some("open") => vec!["triggered", "acknowledged"],
        Some(status @ ("triggered" | "acknowledged" | "resolved")) => vec![status],
        Some(status) => {
            return Err(ApiError::invalid(
                format!("There is no status {status:?}"),
                "Use open, triggered, acknowledged or resolved",
            ));
        }
    }
    .into_iter()
    .map(str::to_owned)
    .collect();
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    let mut items: Vec<Alert> = sqlx::query_as(concat!(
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
    .bind(filter.service)
    .bind(filter.cursor)
    .bind(limit + 1)
    .bind(workspace)
    .bind(actor.readable())
    .bind(&actor.person_key)
    .fetch_all(&mut *connection)
    .await?;
    items = items.into_iter().map(|alert| seen(actor, alert)).collect();
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = items.last().filter(|_| more).map(|alert| alert.id.clone());
    Ok(Page { items, next_cursor })
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Alert>, ApiError> {
    one(&pool, &actor, &id).await.map(Json)
}

pub async fn one(pool: &PgPool, actor: &Actor, id: &str) -> Result<Alert, ApiError> {
    actor.require("alerts:read")?;
    let mut connection = pool.acquire().await?;
    let alert: Option<Alert> = sqlx::query_as(concat!(
        "SELECT ",
        alert!(),
        " FROM alerts WHERE organisation_id = $1 AND id = $2"
    ))
    .bind(&actor.organisation_id)
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    visible(&mut connection, actor, id, alert).await
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Entry {
    at: DateTime<Utc>,
    kind: String,
    person: Option<String>,
    details: Value,
}

pub async fn get_timeline(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Page<Entry>>, ApiError> {
    let items = timeline(&pool, &actor, &id).await?;
    Ok(Json(Page {
        items,
        next_cursor: None,
    }))
}

pub async fn timeline(pool: &PgPool, actor: &Actor, id: &str) -> Result<Vec<Entry>, ApiError> {
    // Also checks that the alert belongs to this organisation.
    one(pool, actor, id).await?;
    let entries = sqlx::query_as(
        "SELECT at, kind, person_key AS person, details FROM alert_timeline
         WHERE alert_id = $1 ORDER BY id",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(entries)
}

pub async fn post_acknowledge(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Alert>, ApiError> {
    acknowledge(&pool, &actor, &id).await.map(Json)
}

/// The first person gets the alert. A later one sees who that is.
pub async fn acknowledge(pool: &PgPool, actor: &Actor, id: &str) -> Result<Alert, ApiError> {
    actor.require("alerts:write")?;
    let person = actor.person()?;
    let mut transaction = pool.begin().await?;
    let alert = lock(&mut transaction, actor, id).await?;
    match alert.status.as_str() {
        "triggered" => {}
        "acknowledged" => return Ok(alert),
        _ => return Err(already_resolved(id)),
    }
    let now = Utc::now();
    let alert: Alert = sqlx::query_as(concat!(
        "UPDATE alerts SET status = 'acknowledged', acknowledged_at = $2, acknowledged_by = $3,
            next_step_at = NULL
         WHERE id = $1 RETURNING ",
        alert!()
    ))
    .bind(id)
    .bind(now)
    .bind(person)
    .fetch_one(&mut *transaction)
    .await?;
    log(&mut transaction, actor, id, now, "acknowledged").await?;
    transaction.commit().await?;
    Ok(seen(actor, alert))
}

pub async fn resolve(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Alert>, ApiError> {
    actor.require("alerts:write")?;
    let mut transaction = pool.begin().await?;
    let alert = lock(&mut transaction, &actor, &id).await?;
    if alert.status == "resolved" {
        return Ok(Json(alert));
    }
    let now = Utc::now();
    let alert: Alert = sqlx::query_as(concat!(
        "UPDATE alerts SET status = 'resolved', resolved_at = $2, next_step_at = NULL
         WHERE id = $1 RETURNING ",
        alert!()
    ))
    .bind(&id)
    .bind(now)
    .fetch_one(&mut *transaction)
    .await?;
    log(&mut transaction, &actor, &id, now, "resolved").await?;
    transaction.commit().await?;
    Ok(Json(seen(&actor, alert)))
}

/// Makes the next step due now. The worker then pages within a second or so.
pub async fn escalate(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Alert>, ApiError> {
    actor.require("alerts:write")?;
    // Paging someone needs an approval when an agent asks for it.
    actor.refuse_agent()?;
    let mut transaction = pool.begin().await?;
    let alert = lock(&mut transaction, &actor, &id).await?;
    match alert.status.as_str() {
        "triggered" => {}
        "acknowledged" => {
            return Err(ApiError::conflict(
                "alert_acknowledged",
                format!(
                    "{} already took this alert",
                    alert.acknowledged_by.unwrap_or_default()
                ),
                "Contact that person",
            ));
        }
        _ => return Err(already_resolved(&id)),
    }
    let (Jsonb(steps), started_at, next_step): (Jsonb<Vec<Step>>, DateTime<Utc>, i32) =
        sqlx::query_as("SELECT steps, steps_start_at, next_step FROM alerts WHERE id = $1")
            .bind(&id)
            .fetch_one(&mut *transaction)
            .await?;
    let now = Utc::now();
    let position = Position {
        started_at,
        next_step: usize::try_from(next_step).unwrap_or_default(),
    };
    let position = run_next_now(&steps, position, now).ok_or_else(|| {
        ApiError::conflict(
            "no_more_steps",
            "Everyone in the escalation policy was already tried",
            "Contact someone directly",
        )
    })?;
    let alert: Alert = sqlx::query_as(concat!(
        "UPDATE alerts SET steps_start_at = $2, next_step_at = least(next_step_at, $3)
         WHERE id = $1 RETURNING ",
        alert!()
    ))
    .bind(&id)
    .bind(position.started_at)
    .bind(now)
    .fetch_one(&mut *transaction)
    .await?;
    log(&mut transaction, &actor, &id, now, "escalated").await?;
    transaction.commit().await?;
    Ok(Json(seen(&actor, alert)))
}

/// The alert when the actor can see it, and else as if it does not exist.
async fn visible(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
    alert: Option<Alert>,
) -> Result<Alert, ApiError> {
    let alert = alert.ok_or_else(|| unknown(id))?;
    if actor.may_read(Some(&alert.workspace_id)) || is_paged(connection, actor, id).await? {
        return Ok(seen(actor, alert));
    }
    Err(unknown(id))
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

/// For a change, which also needs the right to change its workspace, or being paged.
async fn lock(connection: &mut PgConnection, actor: &Actor, id: &str) -> Result<Alert, ApiError> {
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
    Ok(alert)
}

/// Records what an actor did, in the timeline and in the audit log.
async fn log(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
    at: DateTime<Utc>,
    kind: &str,
) -> Result<(), sqlx::Error> {
    let details = json!({ "actor": actor.kind.as_str() });
    let person = actor.person_key.as_deref();
    add_entry(connection, id, at, kind, person, details).await?;
    audit::record(connection, actor, &format!("alert.{kind}"), id, json!({})).await
}

pub async fn add_entry(
    connection: &mut PgConnection,
    alert_id: &str,
    at: DateTime<Utc>,
    kind: &str,
    person: Option<&str>,
    details: Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO alert_timeline (alert_id, at, kind, person_key, details)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(alert_id)
    .bind(at)
    .bind(kind)
    .bind(person)
    .bind(details)
    .execute(connection)
    .await?;
    Ok(())
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no alert {id}"),
        "Find the id with GET /v1/alerts",
    )
}

fn already_resolved(id: &str) -> ApiError {
    ApiError::conflict(
        "alert_resolved",
        format!("The alert {id} is already resolved"),
        "Nothing needs to happen",
    )
}
