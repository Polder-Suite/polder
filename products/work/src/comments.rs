//! What people and agents say about an item.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::get,
};
use chrono::{DateTime, Utc};
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    domain::Text,
    error::ApiError,
    http::{Body, Query},
    id,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{
    history::{self, Differences, Event},
    items::{self, ItemKey},
    shared::{Page, PageQuery, begin_change, cursor, limit, page},
};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/items/{key}/comments", get(list).post(post))
}

type CommentText = Text<20_000>;

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct Comment {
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

async fn insert(
    connection: &mut PgConnection,
    actor: &Actor,
    _workspace: &ChangeableWorkspace,
    item: &ItemKey,
    text: &CommentText,
) -> Result<Comment, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO comments
            (id, organisation_id, project, number, text, person_key, actor, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING id, text, person_key AS person, actor, created_at, position",
    )
    .bind(id::new("cmt"))
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(text)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .fetch_one(connection)
    .await
}

/// The latest ones, oldest first.
pub(crate) async fn latest(
    connection: &mut PgConnection,
    organisation_id: &str,
    item: &ItemKey,
    count: i64,
) -> Result<Vec<Comment>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, text, person_key AS person, actor, created_at, position FROM (
            SELECT * FROM comments
            WHERE organisation_id = $1 AND project = $2 AND number = $3
            ORDER BY position DESC LIMIT $4) AS latest
         ORDER BY position",
    )
    .bind(organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(count)
    .fetch_all(connection)
    .await
}

/// For the API and the MCP tools. In a transaction of `begin_change`.
pub(crate) async fn add(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
    text: &str,
) -> Result<Comment, ApiError> {
    actor.require("items:write")?;
    let text = CommentText::parse("text", text)?;
    let item = items::read(connection, actor, key).await?;
    let workspace = actor.changeable_workspace(Some(&item.workspace_id))?;
    let item = item.key();
    let comment = insert(connection, actor, &workspace, &item, &text).await?;
    let mut differences = Differences::default();
    differences.add("comment", Value::Null, json!(comment.id));
    history::remember(
        connection,
        actor,
        &workspace,
        &item,
        Event::Commented,
        differences,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewComment {
    text: String,
}

async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewComment>,
) -> Result<impl IntoResponse, ApiError> {
    let mut transaction = begin_change(&pool, &actor).await?;
    let comment = add(&mut transaction, &actor, &key, &new.text).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(comment)))
}

/// Oldest first.
async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Page<Comment>>, ApiError> {
    actor.require("items:read")?;
    let mut connection = pool.acquire().await?;
    let item = items::read(&mut connection, &actor, &key).await?.key();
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
