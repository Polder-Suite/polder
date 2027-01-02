//! What a page was after every change, newest first and without the text:
//! `GET /v1/pages/{id}/revisions`.

use crate::domain::emoji::Emoji;
use crate::domain::page::{Kind, Services, Title};
use crate::shared::{List, ListQuery, cursor, cut, limit_of};
use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use polder_core::http::Query;
use serde::Serialize;
use sqlx::{PgConnection, PgPool};

/// `$readable` is the parameter with the ids of the workspaces that may be read.
/// A parent that is elsewhere by now, in a workspace that is hidden, is left out.
macro_rules! entry_columns {
    ($readable:literal) => {
        concat!(
            "revision, action, changed, title, emoji,
             (SELECT p.id FROM pages p
              WHERE p.organisation_id = revisions.organisation_id AND p.id = revisions.parent
                AND (",
            $readable,
            "::text[] IS NULL OR p.workspace_id = ANY(",
            $readable,
            "))) AS parent,
             position, kind, services, note, suggestion, restored_from, person_key AS person,
             actor, at"
        )
    };
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Entry {
    revision: i32,
    /// `created`, `changed`, `suggestion_accepted`, `restored`, `archived` or
    /// `unarchived`.
    action: String,
    /// The fields that are not the same as in the revision before.
    changed: Vec<String>,
    title: Title,
    emoji: Option<Emoji>,
    parent: Option<String>,
    position: i32,
    #[sqlx(try_from = "String")]
    kind: Kind,
    services: Services,
    note: Option<String>,
    suggestion: Option<String>,
    restored_from: Option<i32>,
    /// Who made it, or whom an agent made it for. Empty for a service.
    person: Option<String>,
    actor: String,
    at: DateTime<Utc>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Query(query): Query<ListQuery>,
) -> Result<Json<List<Entry>>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    check_page(&mut connection, &actor, &id).await?;
    let limit = limit_of(query.limit);
    let before = cursor(query.cursor.as_deref())?;
    let entries: Vec<Entry> = sqlx::query_as(concat!(
        "SELECT ",
        entry_columns!("$5"),
        " FROM revisions
          WHERE organisation_id = $1 AND page = $2 AND ($3::bigint IS NULL OR revision < $3)
            AND ($5::text[] IS NULL OR written_in IS NULL OR written_in = ANY($5))
          ORDER BY revision DESC LIMIT $4"
    ))
    .bind(&actor.organisation_id)
    .bind(&id)
    .bind(before)
    .bind(limit + 1)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    Ok(Json(cut(entries, limit, |entry| {
        entry.revision.to_string()
    })))
}

/// Refuses a page that the actor cannot see.
async fn check_page(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<(), ApiError> {
    let found: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages WHERE organisation_id = $1 AND id = $2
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
    Err(unknown(id))
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no page {id}"),
        "Find it with GET /v1/search?q={text} or GET /v1/pages",
    )
}
