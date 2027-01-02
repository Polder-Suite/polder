//! Comments on an item: `POST /v1/items/{key}/comments`.

use crate::{
    domain::{
        history::{Differences, Event},
        item::ItemKey,
    },
    shared::begin_change,
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{access::ChangeableWorkspace, audit, auth::Actor, error::ApiError, http::Body};
use polder_core::{domain::Text, id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

type CommentText = Text<20_000>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewComment {
    text: String,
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
    let (item, workspace_id) = read_item(connection, actor, key).await?;
    let workspace = actor.changeable_workspace(Some(&workspace_id))?;
    let comment = insert(connection, actor, &workspace, &item, &text).await?;
    let mut differences = Differences::default();
    differences.add("comment", Value::Null, json!(comment.id));
    remember(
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
         RETURNING id, text, person_key AS person, actor, created_at",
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

pub(super) async fn handle(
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

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct Comment {
    pub id: String,
    pub text: String,
    /// The writer, or whom an agent wrote it for. Empty for a service.
    pub person: Option<String>,
    /// `person`, `agent` or `service`.
    pub actor: String,
    pub created_at: DateTime<Utc>,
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

/// Part of the change that it is about, in the same transaction.
async fn remember(
    connection: &mut PgConnection,
    actor: &Actor,
    _workspace: &ChangeableWorkspace,
    item: &ItemKey,
    event: Event,
    differences: Differences,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO item_history
            (organisation_id, project, number, at, person_key, actor, kind, changes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(Utc::now())
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(event.as_str())
    .bind(differences.into_value())
    .execute(connection)
    .await?;
    Ok(())
}
