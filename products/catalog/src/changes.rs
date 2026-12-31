use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query},
    id, workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;

use crate::{
    items::{self, Page, SERVICE, lock_organisation},
    services,
};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Change {
    pub id: String,
    /// The key of the item, which can also be of another kind.
    pub service: String,
    /// The key of the workspace of that item.
    pub workspace: String,
    pub at: DateTime<Utc>,
    pub title: String,
    pub version: Option<String>,
    pub url: Option<String>,
}

/// The columns of a change.
macro_rules! change {
    () => {
        "id, service, at, title, version, url,
         (SELECT w.key FROM items i JOIN workspaces w ON w.id = i.workspace_id
          WHERE i.organisation_id = changes.organisation_id AND i.key = changes.service)
             AS workspace"
    };
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewChange {
    title: String,
    version: Option<String>,
    url: Option<String>,
    /// Now, when it is left out.
    at: Option<DateTime<Utc>>,
}

/// `POST /v1/services/{key}/changes`, which is only for services.
pub async fn add(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(service): Path<String>,
    Body(new): Body<NewChange>,
) -> Result<(StatusCode, Json<Change>), ApiError> {
    let change = record(&pool, &actor, &service, Some(SERVICE), new).await?;
    let change = change.ok_or_else(|| services::unknown(&service))?;
    Ok((StatusCode::CREATED, Json(change)))
}

/// `POST /v1/items/{key}/changes`.
pub async fn add_to_item(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(item): Path<String>,
    Body(new): Body<NewChange>,
) -> Result<(StatusCode, Json<Change>), ApiError> {
    let change = record(&pool, &actor, &item, None, new).await?;
    let change = change.ok_or_else(|| items::unknown(&item))?;
    Ok((StatusCode::CREATED, Json(change)))
}

/// `None` when there is no such item, of that kind if one is given.
async fn record(
    pool: &PgPool,
    actor: &Actor,
    item: &str,
    kind: Option<&str>,
    new: NewChange,
) -> Result<Option<Change>, ApiError> {
    actor.require("changes:write")?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let at: Option<String> = sqlx::query_scalar(
        "SELECT workspace_id FROM item_view WHERE organisation_id = $1 AND key = $2
           AND ($3::text IS NULL OR kind = $3)",
    )
    .bind(&actor.organisation_id)
    .bind(item)
    .bind(kind)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(at) = at.filter(|at| actor.may_read(Some(at))) else {
        return Ok(None);
    };
    actor.require_change(Some(&at))?;
    let change: Option<Change> = sqlx::query_as(concat!(
        "INSERT INTO changes (id, organisation_id, service, at, title, version, url)
         SELECT $1, organisation_id, key, $4, $5, $6, $7 FROM item_view
         WHERE organisation_id = $2 AND key = $3 AND ($8::text IS NULL OR kind = $8)
         RETURNING ",
        change!()
    ))
    .bind(id::new("chg"))
    .bind(&actor.organisation_id)
    .bind(item)
    .bind(new.at.unwrap_or_else(Utc::now))
    .bind(&new.title)
    .bind(&new.version)
    .bind(&new.url)
    .bind(kind)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(change) = change else {
        return Ok(None);
    };
    audit::record(
        &mut transaction,
        actor,
        "change.added",
        item,
        json!({ "id": change.id }),
    )
    .await?;
    transaction.commit().await?;
    Ok(Some(change))
}

#[derive(Deserialize)]
pub struct Filter {
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    pub service: Option<String>,
    /// The key of a workspace.
    pub workspace: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Change>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

/// Newest first.
pub async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Change>, ApiError> {
    actor.require("services:read")?;
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    let mut items: Vec<Change> = sqlx::query_as(concat!(
        "SELECT ",
        change!(),
        " FROM changes
         WHERE organisation_id = $1 AND ($2::timestamptz IS NULL OR at >= $2)
           AND ($3::timestamptz IS NULL OR at <= $3) AND ($4::text IS NULL OR service = $4)
           AND ($5::text IS NULL OR (at, id) <
                (SELECT c.at, c.id FROM changes c
                 JOIN items i ON i.organisation_id = c.organisation_id AND i.key = c.service
                 WHERE c.organisation_id = $1 AND c.id = $5
                   AND ($8::text[] IS NULL OR i.workspace_id = ANY($8))))
           AND ($8::text[] IS NULL OR EXISTS (SELECT 1 FROM items i
                WHERE i.organisation_id = $1 AND i.key = changes.service
                  AND i.workspace_id = ANY($8)))
           AND ($7::text IS NULL OR EXISTS (SELECT 1 FROM items i
                WHERE i.organisation_id = $1 AND i.key = changes.service AND i.workspace_id = $7))
         ORDER BY at DESC, id DESC LIMIT $6"
    ))
    .bind(&actor.organisation_id)
    .bind(filter.since)
    .bind(filter.until)
    .bind(filter.service)
    .bind(filter.cursor)
    .bind(limit + 1)
    .bind(workspace)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = items.last().filter(|_| more).map(|item| item.id.clone());
    Ok(Page { items, next_cursor })
}
