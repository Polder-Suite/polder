//! Lists the history of an item: `GET /v1/items/{key}/history`.

use crate::{
    domain::item::ItemKey,
    shared::{Page, PageQuery, cursor, limit, page},
};
use axum::{
    Json,
    extract::{Path, State},
};
use chrono::{DateTime, Utc};
use polder_core::{auth::Actor, error::ApiError, http::Query};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;

/// Oldest first. Also answers for a deleted item.
pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Page<Entry>>, ApiError> {
    actor.require("items:read")?;
    let item = ItemKey::parse(&key).ok_or_else(|| unknown(&key))?;
    let limit = limit(query.limit);
    let after = cursor(query.cursor.as_deref())?;
    // Also for a deleted item, so its project decides.
    let mut connection = pool.acquire().await?;
    let found: Option<String> = sqlx::query_scalar(
        "SELECT key FROM projects WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(item.project.as_str())
    .bind(actor.readable())
    .fetch_optional(&mut *connection)
    .await?;
    found.ok_or_else(|| unknown(&key))?;
    drop(connection);
    let entries: Vec<Entry> = sqlx::query_as(
        "SELECT at, person_key AS person, actor, kind, changes, position FROM item_history
         WHERE organisation_id = $1 AND project = $2 AND number = $3
           AND ($4::bigint IS NULL OR position > $4)
         ORDER BY position LIMIT $5",
    )
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(after)
    .bind(limit + 1)
    .fetch_all(&pool)
    .await?;
    if entries.is_empty() && after.is_none() {
        return Err(unknown(&key));
    }
    Ok(Json(page(entries, limit, |e| e.position.to_string())))
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Entry {
    pub at: DateTime<Utc>,
    pub person: Option<String>,
    pub actor: String,
    /// See [`Event`].
    pub kind: String,
    /// Each changed field with `from` and `to`.
    pub changes: Value,
    #[serde(skip)]
    position: i64,
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items?q={text}",
    )
}
