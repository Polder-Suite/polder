//! One revision with its text: `GET /v1/pages/{id}/revisions/{revision}`.

use crate::domain::emoji::Emoji;
use crate::domain::page::{Kind, PageBody, Services, Title};
use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use polder_core::auth::Actor;
use polder_core::error::ApiError;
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
pub(super) struct Revision {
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
    body: PageBody,
}

/// `revision` is the number, such as `41`. One that was written in a hidden workspace is
/// not there.
pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((id, revision)): Path<(String, String)>,
) -> Result<Json<Revision>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    check_page(&mut connection, &actor, &id).await?;
    let found: Option<Revision> = match revision.parse::<i32>() {
        Ok(number) => {
            sqlx::query_as(concat!(
                "SELECT body, ",
                entry_columns!("$4"),
                " FROM revisions WHERE organisation_id = $1 AND page = $2 AND revision = $3
                    AND ($4::text[] IS NULL OR written_in IS NULL OR written_in = ANY($4))"
            ))
            .bind(&actor.organisation_id)
            .bind(&id)
            .bind(number)
            .bind(actor.readable())
            .fetch_optional(&mut *connection)
            .await?
        }
        Err(_) => None,
    };
    found.map(Json).ok_or_else(|| no_revision(&id, &revision))
}

fn no_revision(page: &str, revision: &str) -> ApiError {
    ApiError::not_found(
        format!("The page {page} has no revision {revision}"),
        format!("Read the numbers with GET /v1/pages/{page}/revisions"),
    )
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
