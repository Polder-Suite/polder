//! Lists the comments of an item: `GET /v1/items/{key}/comments`.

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
use sqlx::{PgConnection, PgPool};

/// Oldest first.
pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Page<Comment>>, ApiError> {
    actor.require("items:read")?;
    let mut connection = pool.acquire().await?;
    let (item, _) = read_item(&mut connection, &actor, &key).await?;
    let limit = limit(query.limit);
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

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Comment {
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

/// The number and workspace of an item that the actor can see.
async fn read_item(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<(ItemKey, String), ApiError> {
    let item = ItemKey::parse(key).ok_or_else(|| unknown(key))?;
    let workspace: Option<String> = sqlx::query_scalar(
        "SELECT p.workspace_id FROM items i
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         WHERE i.organisation_id = $1 AND i.project = $2 AND i.number = $3
           AND ($4::text[] IS NULL OR p.workspace_id = ANY($4))",
    )
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    let workspace = workspace.ok_or_else(|| unknown(key))?;
    Ok((item, workspace))
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items?q={text}",
    )
}
