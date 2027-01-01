//! The queries on changes. What is saved comes from [`super::domain`].

use chrono::{DateTime, Utc};
use polder_core::{access::ChangeableWorkspace, auth::Actor, id};
use serde::Serialize;
use sqlx::PgConnection;

use super::domain::Details;
use crate::items::Kind;

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Change {
    pub id: String,
    /// The key of the item, which can also be of another kind.
    pub service: String,
    /// The key of the workspace of that item.
    pub workspace: String,
    pub at: DateTime<Utc>,
    pub title: String,
    pub version: Option<String>,
    pub url: Option<String>,
}

/// The columns of a change.
macro_rules! change {
    () => {
        "id, service, at, title, version, url,
         (SELECT w.key FROM items i JOIN workspaces w ON w.id = i.workspace_id
          WHERE i.organisation_id = changes.organisation_id AND i.key = changes.service)
             AS workspace"
    };
}

/// The id of the workspace of an item, of this kind if one is given. Also of an item
/// that the caller may not see.
pub async fn workspace_of(
    connection: &mut PgConnection,
    organisation_id: &str,
    item: &str,
    kind: Option<Kind>,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT workspace_id FROM item_view WHERE organisation_id = $1 AND key = $2
           AND ($3::text IS NULL OR kind = $3)",
    )
    .bind(organisation_id)
    .bind(item)
    .bind(kind)
    .fetch_optional(connection)
    .await
}

/// Adds a change to an item of this workspace. `item` is only looked up, and there is
/// no change when it does not exist or is of another kind.
pub async fn add(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    item: &str,
    kind: Option<Kind>,
    at: DateTime<Utc>,
    details: &Details,
) -> Result<Option<Change>, sqlx::Error> {
    sqlx::query_as(concat!(
        "INSERT INTO changes (id, organisation_id, service, at, title, version, url)
         SELECT $1, organisation_id, key, $4, $5, $6, $7 FROM item_view
         WHERE organisation_id = $2 AND key = $3 AND ($8::text IS NULL OR kind = $8)
         RETURNING ",
        change!()
    ))
    .bind(id::new("chg"))
    .bind(organisation_id)
    .bind(item)
    .bind(at)
    .bind(&details.title)
    .bind(&details.version)
    .bind(&details.url)
    .bind(kind)
    .fetch_optional(connection)
    .await
}

/// What a list is narrowed down to. The text in it is only compared with.
pub struct Wanted {
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    pub service: Option<String>,
    /// The id, and only of one that the actor can see.
    pub workspace_id: Option<String>,
    pub cursor: Option<String>,
}

/// Newest first, and only what the actor can see.
pub async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    wanted: &Wanted,
    limit: i64,
) -> Result<Vec<Change>, sqlx::Error> {
    sqlx::query_as(concat!(
        "SELECT ",
        change!(),
        " FROM changes
         WHERE organisation_id = $1 AND ($2::timestamptz IS NULL OR at >= $2)
           AND ($3::timestamptz IS NULL OR at <= $3) AND ($4::text IS NULL OR service = $4)
           AND ($5::text IS NULL OR (at, id) <
                (SELECT c.at, c.id FROM changes c
                 JOIN items i ON i.organisation_id = c.organisation_id AND i.key = c.service
                 WHERE c.organisation_id = $1 AND c.id = $5
                   AND ($8::text[] IS NULL OR i.workspace_id = ANY($8))))
           AND ($8::text[] IS NULL OR EXISTS (SELECT 1 FROM items i
                WHERE i.organisation_id = $1 AND i.key = changes.service
                  AND i.workspace_id = ANY($8)))
           AND ($7::text IS NULL OR EXISTS (SELECT 1 FROM items i
                WHERE i.organisation_id = $1 AND i.key = changes.service AND i.workspace_id = $7))
         ORDER BY at DESC, id DESC LIMIT $6"
    ))
    .bind(&actor.organisation_id)
    .bind(wanted.since)
    .bind(wanted.until)
    .bind(&wanted.service)
    .bind(&wanted.cursor)
    .bind(limit)
    .bind(&wanted.workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}
