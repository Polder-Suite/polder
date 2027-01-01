//! What a page was after every change, and going back to it.

use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{auth::Actor, error::ApiError, http::Query};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};

use super::{
    List, ListQuery, check_revision, cursor, cut, lock_organisation,
    pages::{self, Full, Why},
    revision_etag,
};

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

/// A revision without its text, as in lists.
#[derive(Serialize, sqlx::FromRow)]
pub struct Entry {
    pub revision: i32,
    /// `created`, `changed`, `suggestion_accepted`, `restored`, `archived` or
    /// `unarchived`.
    pub action: String,
    /// The fields that are not the same as in the revision before.
    pub changed: Vec<String>,
    pub title: String,
    pub emoji: Option<String>,
    pub parent: Option<String>,
    pub position: i32,
    pub kind: String,
    pub services: Vec<String>,
    pub note: Option<String>,
    pub suggestion: Option<String>,
    pub restored_from: Option<i32>,
    /// Who made it, or whom an agent made it for. Empty for a service.
    pub person: Option<String>,
    pub actor: String,
    pub at: DateTime<Utc>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Revision {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub entry: Entry,
    pub body: String,
}

/// Newest first.
pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Query(query): Query<ListQuery>,
) -> Result<Json<List<Entry>>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    pages::read(&mut connection, &actor, &id).await?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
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
    .bind(cursor(query.cursor.as_deref())?)
    .bind(limit + 1)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    Ok(Json(cut(entries, limit, |entry| {
        entry.revision.to_string()
    })))
}

/// `revision` is the number, such as `41`. One that was written in a hidden
/// workspace is not there.
pub(crate) async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    page: &str,
    revision: &str,
) -> Result<Revision, ApiError> {
    let found: Option<Revision> = match revision.parse::<i32>() {
        Ok(number) => {
            sqlx::query_as(concat!(
                "SELECT body, ",
                entry_columns!("$4"),
                " FROM revisions WHERE organisation_id = $1 AND page = $2 AND revision = $3
                    AND ($4::text[] IS NULL OR written_in IS NULL OR written_in = ANY($4))"
            ))
            .bind(&actor.organisation_id)
            .bind(page)
            .bind(number)
            .bind(actor.readable())
            .fetch_optional(connection)
            .await?
        }
        Err(_) => None,
    };
    found.ok_or_else(|| {
        ApiError::not_found(
            format!("The page {page} has no revision {revision}"),
            format!("Read the numbers with GET /v1/pages/{page}/revisions"),
        )
    })
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((id, revision)): Path<(String, String)>,
) -> Result<Json<Revision>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    pages::read(&mut connection, &actor, &id).await?;
    read(&mut connection, &actor, &id, &revision)
        .await
        .map(Json)
}

/// Makes a new revision with the title, emoji, text, kind and services of an old one.
/// The page stays where it is, because its old parent may be gone.
pub async fn restore(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((id, revision)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("pages:write")?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let old = pages::read(&mut transaction, &actor, &id).await?;
    pages::check_editor(&mut transaction, &actor, &old).await?;
    pages::check_not_archived(&old)?;
    check_revision(&headers, old.summary.revision)?;
    let wanted = read(&mut transaction, &actor, &id, &revision).await?;
    let mut new = old.clone();
    new.body = wanted.body;
    new.summary.title = wanted.entry.title;
    new.summary.emoji = wanted.entry.emoji;
    new.summary.kind = wanted.entry.kind;
    new.summary.services = wanted.entry.services;
    let why = Why {
        restored_from: Some(wanted.entry.revision),
        ..Why::new("restored", None)
    };
    let page = pages::save(&mut transaction, &actor, &old, new, why).await?;
    transaction.commit().await?;
    Ok((revision_etag(page.summary.revision), Json(Full::from(page))))
}
