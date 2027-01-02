//! Lists pages without their text, newest first in the order they were made:
//! `GET /v1/pages`.

use crate::domain::emoji::Emoji;
use crate::domain::page::{Kind, Services, Title};
use crate::shared::{List, cursor, cut, limit_of};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use polder_core::auth::Actor;
use polder_core::domain::Key;
use polder_core::error::ApiError;
use polder_core::http::Query;
use polder_core::workspaces;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
pub(super) struct Filter {
    /// The key of a workspace.
    workspace: Option<String>,
    /// The id of a collection.
    collection: Option<String>,
    kind: Option<Kind>,
    service: Option<String>,
    /// `true` for only the archived pages. Otherwise only the others.
    archived: Option<bool>,
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Summary {
    #[serde(skip)]
    seq: i64,
    id: String,
    /// The key of its workspace.
    workspace: String,
    /// The id of its collection.
    collection: String,
    title: Title,
    /// One emoji in front of the title.
    emoji: Option<Emoji>,
    parent: Option<String>,
    position: i32,
    #[sqlx(try_from = "String")]
    kind: Kind,
    services: Services,
    revision: i32,
    /// The writer, or whom an agent wrote it for. Empty for a service.
    created_by: Option<String>,
    /// `person`, `agent` or `service`.
    created_actor: String,
    created_at: DateTime<Utc>,
    updated_by: Option<String>,
    updated_actor: String,
    updated_at: DateTime<Utc>,
    archived_at: Option<DateTime<Utc>>,
    /// The path in the screens of Docs.
    link: String,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<List<Summary>>, ApiError> {
    actor.require("pages:read")?;
    let limit = limit_of(filter.limit);
    let service = filter.service.as_deref();
    let service = service.map(|key| Key::parse("service", key)).transpose()?;
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace_id = workspaces::filter(&mut connection, &actor, asked).await?;
    if let Some(id) = &filter.collection {
        check_collection(&mut connection, &actor, id).await?;
    }
    let before = cursor(filter.cursor.as_deref())?;
    let pages: Vec<Summary> = sqlx::query_as(
        "SELECT seq, id,
             (SELECT key FROM workspaces w WHERE w.id = pages.workspace_id) AS workspace,
             collection_id AS collection,
             title, emoji, parent, position, kind, services, revision,
             created_by, created_actor, created_at, updated_by, updated_actor, updated_at,
             archived_at, '/pages/' || id AS link
         FROM pages
         WHERE organisation_id = $1
           AND ($3::text IS NULL OR workspace_id = $3)
           AND ($4::text IS NULL OR kind = $4)
           AND ($5::text IS NULL OR $5 = ANY(services))
           AND (archived_at IS NOT NULL) = $6
           AND ($7::bigint IS NULL OR seq < $7)
           AND ($8::text[] IS NULL OR workspace_id = ANY($8))
           AND ($9::text IS NULL OR collection_id = $9)
         ORDER BY seq DESC LIMIT $2",
    )
    .bind(&actor.organisation_id)
    .bind(limit + 1)
    .bind(workspace_id)
    .bind(filter.kind.map(Kind::as_str))
    .bind(service.map(Key::into_string))
    .bind(filter.archived.unwrap_or(false))
    .bind(before)
    .bind(actor.readable())
    .bind(filter.collection)
    .fetch_all(&mut *connection)
    .await?;
    Ok(Json(cut(pages, limit, |page| page.seq.to_string())))
}

/// Refuses a collection that the actor cannot see.
async fn check_collection(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<(), ApiError> {
    let found: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM collections WHERE organisation_id = $1 AND id = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3)))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_one(connection)
    .await?;
    if found {
        return Ok(());
    }
    Err(unknown_collection(id))
}

fn unknown_collection(id: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        "unknown_collection",
        format!("There is no collection {id:?}"),
        "Look up the ids with GET /v1/collections",
    )
}
