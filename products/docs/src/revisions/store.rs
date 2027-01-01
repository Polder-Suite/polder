//! The queries on revisions. They are only added, and never changed.

use chrono::{DateTime, Utc};
use polder_core::{access::ChangeableWorkspace, audit, auth::Actor, error::ApiError};
use serde::Serialize;
use serde_json::json;
use sqlx::PgConnection;

use super::domain::Action;
use crate::{
    pages::{Emoji, Kind, Page, PageBody, Services, Title},
    shared::Note,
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
pub(crate) struct Entry {
    pub revision: i32,
    /// `created`, `changed`, `suggestion_accepted`, `restored`, `archived` or
    /// `unarchived`.
    pub action: String,
    /// The fields that are not the same as in the revision before.
    pub changed: Vec<String>,
    pub title: Title,
    pub emoji: Option<Emoji>,
    pub parent: Option<String>,
    pub position: i32,
    #[sqlx(try_from = "String")]
    pub kind: Kind,
    pub services: Services,
    pub note: Option<String>,
    pub suggestion: Option<String>,
    pub restored_from: Option<i32>,
    /// Who made it, or whom an agent made it for. Empty for a service.
    pub person: Option<String>,
    pub actor: String,
    pub at: DateTime<Utc>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct Revision {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub entry: Entry,
    pub body: PageBody,
}

/// Those of a page, newest first. `before` is the cursor.
pub(super) async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    page: &str,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<Entry>, sqlx::Error> {
    sqlx::query_as(concat!(
        "SELECT ",
        entry_columns!("$5"),
        " FROM revisions
          WHERE organisation_id = $1 AND page = $2 AND ($3::bigint IS NULL OR revision < $3)
            AND ($5::text[] IS NULL OR written_in IS NULL OR written_in = ANY($5))
          ORDER BY revision DESC LIMIT $4"
    ))
    .bind(&actor.organisation_id)
    .bind(page)
    .bind(before)
    .bind(limit)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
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

/// Keeps the whole page as it is now.
pub(crate) async fn remember(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    page: &Page,
    action: Action<'_>,
    note: Option<&Note>,
    changed: &[&str],
) -> Result<(), sqlx::Error> {
    let Page { summary, body } = page;
    sqlx::query(
        "INSERT INTO revisions
            (organisation_id, page, revision, action, changed, title, body, parent, position, kind,
             services, note, suggestion, restored_from, person_key, actor, at, written_in, emoji)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17,
             $18, $19)",
    )
    .bind(&actor.organisation_id)
    .bind(&summary.id)
    .bind(summary.revision)
    .bind(action.as_str())
    .bind(changed)
    .bind(&summary.title)
    .bind(body)
    .bind(&summary.parent)
    .bind(summary.position)
    .bind(summary.kind.as_str())
    .bind(&summary.services)
    .bind(note)
    .bind(action.suggestion())
    .bind(action.restored_from())
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(summary.updated_at)
    .bind(workspace.id())
    .bind(&summary.emoji)
    .execute(&mut *connection)
    .await?;
    audit::record(
        connection,
        actor,
        &format!("page.{}", action.as_str()),
        &summary.id,
        json!({
            "revision": summary.revision,
            "changed": changed,
            "suggestion": action.suggestion(),
            "restored_from": action.restored_from(),
        }),
    )
    .await
}
