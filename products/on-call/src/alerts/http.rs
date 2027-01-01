//! The routes for alerts. The MCP tools use the same functions.

use axum::{
    Json,
    extract::{Path, State},
};
use chrono::Utc;
use polder_core::{auth::Actor, error::ApiError, http::Query, workspaces};
use serde::Deserialize;
use sqlx::PgPool;

use super::{
    domain::Status,
    store::{self, Alert, Entry, Wanted},
};
use crate::{page::Page, people::Person, policies::run_next_now};

#[derive(Deserialize)]
pub(crate) struct Filter {
    /// `triggered`, `acknowledged`, `resolved`, or `open` for the first two.
    pub status: Option<String>,
    pub service: Option<String>,
    /// The key of a workspace. What the actor was paged for in a workspace that they
    /// cannot see is included too, because no list of theirs would have it.
    pub workspace: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Alert>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

pub(crate) async fn find(
    pool: &PgPool,
    actor: &Actor,
    filter: Filter,
) -> Result<Page<Alert>, ApiError> {
    actor.require("alerts:read")?;
    let statuses = Status::asked(filter.status.as_deref())?;
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    let wanted = Wanted {
        statuses,
        service: filter.service.as_deref(),
        workspace_id: workspace.as_deref(),
        before: filter.cursor.as_deref(),
        // One more, to know whether there is a next page.
        limit: limit + 1,
    };
    let mut items = store::list(&mut connection, actor, wanted).await?;
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = items.last().filter(|_| more).map(|alert| alert.id.clone());
    Ok(Page { items, next_cursor })
}

pub(super) async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Alert>, ApiError> {
    one(&pool, &actor, &id).await.map(Json)
}

pub(crate) async fn one(pool: &PgPool, actor: &Actor, id: &str) -> Result<Alert, ApiError> {
    actor.require("alerts:read")?;
    let mut connection = pool.acquire().await?;
    store::find(&mut connection, actor, id).await
}

pub(super) async fn get_timeline(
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

pub(crate) async fn timeline(
    pool: &PgPool,
    actor: &Actor,
    id: &str,
) -> Result<Vec<Entry>, ApiError> {
    // Also checks that the alert belongs to this organisation.
    one(pool, actor, id).await?;
    Ok(store::timeline(pool, id).await?)
}

pub(super) async fn post_acknowledge(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Alert>, ApiError> {
    acknowledge(&pool, &actor, &id).await.map(Json)
}

/// The first person gets the alert. A later one sees who that is.
pub(super) async fn acknowledge(pool: &PgPool, actor: &Actor, id: &str) -> Result<Alert, ApiError> {
    actor.require("alerts:write")?;
    let person = Person::acting(actor)?;
    let mut transaction = pool.begin().await?;
    let (held, alert) = store::lock(&mut transaction, actor, id).await?;
    match alert.status {
        Status::Triggered => {}
        Status::Acknowledged => return Ok(alert),
        Status::Resolved => return Err(already_resolved(id)),
    }
    let alert = store::acknowledge(&mut transaction, actor, &held, &person, Utc::now()).await?;
    transaction.commit().await?;
    Ok(alert)
}

pub(super) async fn resolve(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Alert>, ApiError> {
    actor.require("alerts:write")?;
    let mut transaction = pool.begin().await?;
    let (held, alert) = store::lock(&mut transaction, &actor, &id).await?;
    if alert.status == Status::Resolved {
        return Ok(Json(alert));
    }
    let alert = store::resolve_by_actor(&mut transaction, &actor, &held, Utc::now()).await?;
    transaction.commit().await?;
    Ok(Json(alert))
}

/// Makes the next step due now. The worker then pages within a second or so.
pub(super) async fn escalate(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Alert>, ApiError> {
    actor.require("alerts:write")?;
    // Paging someone needs an approval when an agent asks for it.
    actor.refuse_agent()?;
    let mut transaction = pool.begin().await?;
    let (held, alert) = store::lock(&mut transaction, &actor, &id).await?;
    match alert.status {
        Status::Triggered => {}
        Status::Acknowledged => {
            return Err(ApiError::conflict(
                "alert_acknowledged",
                format!(
                    "{} already took this alert",
                    alert.acknowledged_by.unwrap_or_default()
                ),
                "Contact that person",
            ));
        }
        Status::Resolved => return Err(already_resolved(&id)),
    }
    let (steps, position) = store::progress(&mut transaction, &held).await?;
    let now = Utc::now();
    let position = run_next_now(&steps, position, now).ok_or_else(|| {
        ApiError::conflict(
            "no_more_steps",
            "Everyone in the escalation policy was already tried",
            "Contact someone directly",
        )
    })?;
    let alert = store::escalate(&mut transaction, &actor, &held, position, now).await?;
    transaction.commit().await?;
    Ok(Json(alert))
}

fn already_resolved(id: &str) -> ApiError {
    ApiError::conflict(
        "alert_resolved",
        format!("The alert {id} is already resolved"),
        "Nothing needs to happen",
    )
}
