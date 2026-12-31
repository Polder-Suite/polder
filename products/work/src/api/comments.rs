//! Comments and history of an item.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query},
    id,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{Page, PageQuery, cursor, items, lock_organisation, page, projects, required};

#[derive(Serialize, sqlx::FromRow)]
pub struct Comment {
    pub id: String,
    pub text: String,
    /// The writer, or whom an agent wrote it for. Empty for a service.
    pub person: Option<String>,
    /// `person`, `agent` or `service`.
    pub actor: String,
    pub created_at: DateTime<Utc>,
    #[serde(skip)]
    position: i64,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Entry {
    pub at: DateTime<Utc>,
    pub person: Option<String>,
    pub actor: String,
    /// `created`, `changed`, `moved`, `commented` or `deleted`.
    pub kind: String,
    /// Each changed field with `from` and `to`.
    pub changes: Value,
    #[serde(skip)]
    position: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewComment {
    text: String,
}

pub async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewComment>,
) -> Result<impl IntoResponse, ApiError> {
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let comment = add(&mut transaction, &actor, &key, &new.text).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(comment)))
}

/// The caller holds the lock of the organisation.
pub(crate) async fn add(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
    text: &str,
) -> Result<Comment, ApiError> {
    actor.require("items:write")?;
    let text = required("text", text, 20_000)?;
    let item = items::read(connection, actor, key).await?;
    actor.require_change(Some(&item.workspace_id))?;
    let comment: Comment = sqlx::query_as(
        "INSERT INTO comments
            (id, organisation_id, project, number, text, person_key, actor, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING id, text, person_key AS person, actor, created_at, position",
    )
    .bind(id::new("cmt"))
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(&text)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .fetch_one(&mut *connection)
    .await?;
    items::remember(
        connection,
        actor,
        &item.project,
        item.number,
        "commented",
        json!({ "comment": { "from": null, "to": comment.id } }),
    )
    .await?;
    audit::record(
        connection,
        actor,
        "item.commented",
        key,
        json!({ "comment": comment.id }),
    )
    .await?;
    Ok(comment)
}

/// Oldest first.
pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Page<Comment>>, ApiError> {
    actor.require("items:read")?;
    let mut connection = pool.acquire().await?;
    let item = items::read(&mut connection, &actor, &key).await?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let comments: Vec<Comment> = sqlx::query_as(
        "SELECT id, text, person_key AS person, actor, created_at, position FROM comments
         WHERE organisation_id = $1 AND project = $2 AND number = $3
           AND ($4::bigint IS NULL OR position > $4)
         ORDER BY position LIMIT $5",
    )
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(cursor(query.cursor.as_deref())?)
    .bind(limit + 1)
    .fetch_all(&mut *connection)
    .await?;
    Ok(Json(page(comments, limit, |c| c.position.to_string())))
}

/// Oldest first. Also answers for a deleted item.
pub async fn history(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Page<Entry>>, ApiError> {
    actor.require("items:read")?;
    let (project, number) =
        crate::status::parse_item_key(&key).ok_or_else(|| items::unknown(&key))?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let after = cursor(query.cursor.as_deref())?;
    // Also for a deleted item, so its project decides.
    let mut connection = pool.acquire().await?;
    projects::workspace_of(&mut connection, &actor, project)
        .await?
        .ok_or_else(|| items::unknown(&key))?;
    drop(connection);
    let entries: Vec<Entry> = sqlx::query_as(
        "SELECT at, person_key AS person, actor, kind, changes, position FROM item_history
         WHERE organisation_id = $1 AND project = $2 AND number = $3
           AND ($4::bigint IS NULL OR position > $4)
         ORDER BY position LIMIT $5",
    )
    .bind(&actor.organisation_id)
    .bind(project)
    .bind(number)
    .bind(after)
    .bind(limit + 1)
    .fetch_all(&pool)
    .await?;
    if entries.is_empty() && after.is_none() {
        return Err(items::unknown(&key));
    }
    Ok(Json(page(entries, limit, |e| e.position.to_string())))
}
