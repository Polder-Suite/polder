//! What happened to an item. Nothing in it is ever changed or removed.

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use chrono::{DateTime, Utc};
use polder_core::{access::ChangeableWorkspace, auth::Actor, error::ApiError, http::Query};
use serde::Serialize;
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{
    items::{self, ItemKey},
    projects,
    shared::{Page, PageQuery, cursor, limit, page},
};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/items/{key}/history", get(list))
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Event {
    Created,
    Changed,
    Moved,
    Commented,
    Deleted,
}

impl Event {
    fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Changed => "changed",
            Self::Moved => "moved",
            Self::Commented => "commented",
            Self::Deleted => "deleted",
        }
    }
}

/// The fields that are different now, each with `from` and `to`.
#[derive(Debug, Default)]
pub(crate) struct Differences(Map<String, Value>);

impl Differences {
    /// For a field that always counts, also when it stays the same.
    pub fn add(&mut self, field: &str, from: Value, to: Value) {
        self.0
            .insert(field.to_owned(), json!({ "from": from, "to": to }));
    }

    /// Leaves out what stays the same. Nothing and an empty list are the same.
    pub fn note(&mut self, field: &str, from: Value, to: Value) {
        let empty = |value: &Value| value.is_null() || value.as_array().is_some_and(Vec::is_empty);
        if from != to && !(empty(&from) && empty(&to)) {
            self.add(field, from, to);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn fields(&self) -> Vec<&String> {
        self.0.keys().collect()
    }
}

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct Entry {
    pub at: DateTime<Utc>,
    pub person: Option<String>,
    pub actor: String,
    /// See [`Event`].
    pub kind: String,
    /// Each changed field with `from` and `to`.
    pub changes: Value,
    #[serde(skip)]
    position: i64,
}

/// Part of the change that it is about, in the same transaction.
pub(crate) async fn remember(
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
    .bind(Value::Object(differences.0))
    .execute(connection)
    .await?;
    Ok(())
}

/// The latest ones, oldest first.
pub(crate) async fn latest(
    connection: &mut PgConnection,
    organisation_id: &str,
    item: &ItemKey,
    count: i64,
) -> Result<Vec<Entry>, sqlx::Error> {
    sqlx::query_as(
        "SELECT at, person_key AS person, actor, kind, changes, position FROM (
            SELECT * FROM item_history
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

/// Oldest first. Also answers for a deleted item.
async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Page<Entry>>, ApiError> {
    actor.require("items:read")?;
    let item = ItemKey::parse(&key).ok_or_else(|| items::unknown(&key))?;
    let limit = limit(query.limit);
    let after = cursor(query.cursor.as_deref())?;
    // Also for a deleted item, so its project decides.
    let mut connection = pool.acquire().await?;
    projects::find(&mut connection, &actor, item.project.as_str())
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
    .bind(&item.project)
    .bind(item.number)
    .bind(after)
    .bind(limit + 1)
    .fetch_all(&pool)
    .await?;
    if entries.is_empty() && after.is_none() {
        return Err(items::unknown(&key));
    }
    Ok(Json(page(entries, limit, |e| e.position.to_string())))
}
