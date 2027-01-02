//! One item with its sources and relations: `GET /v1/items/{key}`.

use crate::domain::{
    item::{Description, Kind, Lifecycle, Properties},
    relation::{KnownFrom, RelationType},
};
use axum::{
    Json,
    extract::{Path, State},
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{
    auth::Actor,
    domain::{Key, Name},
    error::ApiError,
    http::etag,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("services:read")?;
    let mut connection = pool.acquire().await?;
    let organisation = &actor.organisation_id;
    let (item, version) = read(&mut connection, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    let sources = seen_by(&mut connection, organisation, &key).await?;
    let outgoing = outgoing(&mut connection, organisation, &key).await?;
    let incoming = incoming(&mut connection, organisation, &key).await?;
    // Read after the version: a save in between then makes `If-Match` fail.
    let set = set_by_hand(&mut connection, organisation, &key).await?;
    let mut body = json!(item);
    body["set_by_hand"] = json!(set);
    body["sources"] = json!(sources);
    body["relations"] = json!(outgoing);
    body["incoming"] = json!(incoming);
    Ok((etag(version), Json(body)))
}

/// What people and sources say together.
#[derive(Serialize, sqlx::FromRow)]
struct Item {
    key: Key,
    /// The key of its workspace.
    workspace: String,
    name: String,
    description: Option<String>,
    owner: Option<Key>,
    kind: Kind,
    properties: Value,
    lifecycle: Lifecycle,
    /// Every source that knew this item stopped seeing it.
    missing: bool,
}

/// The item and its version, when there is one that the actor can see.
async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<(Item, i32)>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct Row {
        #[sqlx(flatten)]
        item: Item,
        version: i32,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT key, workspace, name, description, owner, kind, properties, lifecycle, missing,
                version
         FROM item_view WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| (row.item, row.version)))
}

/// What `PUT` stored, so that a form can send it back without fixing what sources say.
#[derive(Default, Serialize, sqlx::FromRow)]
struct SetByHand {
    name: Option<Name>,
    description: Option<Description>,
    owner: Option<Key>,
    kind: Option<Kind>,
    properties: Properties,
    lifecycle: Lifecycle,
}

async fn set_by_hand(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<SetByHand, sqlx::Error> {
    let row = sqlx::query_as(
        "SELECT name, description, owner, kind, properties, lifecycle FROM items
         WHERE organisation_id = $1 AND key = $2",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_optional(connection)
    .await?;
    Ok(row.unwrap_or_default())
}

#[derive(Serialize, sqlx::FromRow)]
struct SeenBy {
    source: String,
    missing: bool,
    seen_at: DateTime<Utc>,
}

/// The sources that know or knew this item, by name.
async fn seen_by(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<SeenBy>, sqlx::Error> {
    sqlx::query_as(
        "SELECT source, missing, seen_at FROM item_sources
         WHERE organisation_id = $1 AND item = $2 ORDER BY source",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// A relation as one of its two items sees it.
#[derive(Serialize, sqlx::FromRow)]
struct Related {
    #[serde(rename = "type")]
    #[sqlx(rename = "type")]
    kind: RelationType,
    /// The item on the other side.
    item: String,
    known_from: KnownFrom,
    /// The source that saw it. Empty when a person declared it.
    source: Option<String>,
}

/// From this item to others.
async fn outgoing(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<Related>, sqlx::Error> {
    sqlx::query_as(
        "SELECT type, target AS item, known_from, nullif(source, '') AS source FROM relations
         WHERE organisation_id = $1 AND relations.item = $2
         ORDER BY type, target, relations.source",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// From others to this item.
async fn incoming(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<Related>, sqlx::Error> {
    sqlx::query_as(
        "SELECT type, item, known_from, nullif(source, '') AS source FROM relations
         WHERE organisation_id = $1 AND target = $2
         ORDER BY type, relations.item, relations.source",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items, or create it with PUT /v1/items/{key}",
    )
}
