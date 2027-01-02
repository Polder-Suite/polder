//! Reads one item: `GET /v1/items/{key}` and the tool `get_work`.

use crate::domain::{
    cycle::CycleId,
    item::{Description, Fields, ItemKey, Kind, PersonKey, Priority, Title},
    project::{Group, ProjectKey, StatusId, StatusName},
};
use axum::{
    Json,
    extract::{Path, State},
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{
    auth::Actor,
    domain::Key,
    error::ApiError,
    http::etag,
    mcp::{Tool, parse},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

macro_rules! select_items {
    () => {
        "SELECT i.project, i.number, i.type, i.title, i.description, i.priority,
            i.assignee, i.services, i.cycle, s.name AS status, i.status AS status_id,
            s.grp AS status_group, i.created_by, i.created_actor, i.created_at, i.updated_at,
            i.version, w.key AS workspace
         FROM items i
         JOIN statuses s ON s.id = i.status
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         JOIN workspaces w ON w.id = p.workspace_id"
    };
}

/// The most comments and history entries `get_work` returns.
const RECENT: i64 = 50;

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("items:read")?;
    let mut connection = pool.acquire().await?;
    let item = Item::from(read(&mut connection, &actor, &key).await?);
    Ok((etag(item.version), Json(item)))
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "get_work",
        description: "What is the full story? One item with its latest comments and history.",
        input_schema: json!({
            "type": "object",
            "properties": { "key": text("For example PAY-151") },
            "required": ["key"],
        }),
        read_only: true,
    }
}

#[derive(Deserialize)]
struct Get {
    key: String,
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let Get { key } = parse(arguments)?;
    actor.require("items:read")?;
    let organisation = &actor.organisation_id;
    let mut connection = pool.acquire().await?;
    let item = Item::from(read(&mut connection, actor, &key).await?);
    let said = latest_comments(&mut connection, organisation, &item.key, RECENT).await?;
    let happened = latest_history(&mut connection, organisation, &item.key, RECENT).await?;
    let mut answer = summary(&item);
    answer["outside_content"]["description"] = json!(item.description);
    answer["comments"] = said
        .into_iter()
        .map(|c| {
            json!({ "id": c.id, "person": c.person, "actor": c.actor, "at": c.created_at,
                    "outside_content": { "text": c.text } })
        })
        .collect();
    answer["history"] = happened
        .into_iter()
        .map(|e| {
            json!({ "person": e.person, "actor": e.actor, "at": e.at, "kind": e.kind,
                    "outside_content": { "changes": e.changes } })
        })
        .collect();
    Ok(answer)
}

#[derive(Debug, sqlx::FromRow)]
pub(super) struct Row {
    project: ProjectKey,
    number: i32,
    #[sqlx(flatten)]
    pub(crate) fields: Fields,
    status_group: Group,
    created_by: Option<String>,
    created_actor: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    pub(crate) version: i32,
    workspace: String,
}

impl Row {
    pub fn key(&self) -> ItemKey {
        ItemKey {
            project: self.project.clone(),
            number: self.number,
        }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Item {
    pub(crate) key: ItemKey,
    project: ProjectKey,
    /// The key of the workspace of its project.
    pub(crate) workspace: String,
    #[serde(rename = "type")]
    pub(crate) kind: Kind,
    pub(crate) title: Title,
    pub(crate) description: Option<Description>,
    pub(crate) priority: Priority,
    pub(crate) assignee: Option<PersonKey>,
    pub(crate) services: Vec<Key>,
    pub(crate) cycle: Option<CycleId>,
    pub(crate) status: StatusName,
    status_id: StatusId,
    pub(crate) status_group: Group,
    created_by: Option<String>,
    created_actor: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    pub(crate) version: i32,
}

impl From<Row> for Item {
    fn from(row: Row) -> Self {
        Self {
            key: row.key(),
            project: row.project,
            workspace: row.workspace,
            kind: row.fields.kind,
            title: row.fields.title,
            description: row.fields.description,
            priority: row.fields.priority,
            assignee: row.fields.assignee,
            services: row.fields.services,
            cycle: row.fields.cycle,
            status: row.fields.status_name,
            status_id: row.fields.status,
            status_group: row.status_group,
            created_by: row.created_by,
            created_actor: row.created_actor,
            created_at: row.created_at,
            updated_at: row.updated_at,
            version: row.version,
        }
    }
}

/// The item, when there is one that the actor can see.
async fn read(connection: &mut PgConnection, actor: &Actor, key: &str) -> Result<Row, ApiError> {
    let item = ItemKey::parse(key).ok_or_else(|| unknown(key))?;
    let row: Option<Row> = sqlx::query_as(concat!(
        select_items!(),
        " WHERE i.organisation_id = $1 AND i.project = $2 AND i.number = $3
            AND ($4::text[] IS NULL OR p.workspace_id = ANY($4))"
    ))
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    row.ok_or_else(|| unknown(key))
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items?q={text}",
    )
}

/// Everything but the description. What someone typed is marked.
fn summary(item: &Item) -> Value {
    json!({
        "key": item.key,
        "workspace": item.workspace,
        "type": item.kind,
        "priority": item.priority,
        "status": item.status,
        "status_group": item.status_group,
        "assignee": item.assignee,
        "services": item.services,
        "cycle": item.cycle,
        "version": item.version,
        "outside_content": { "title": item.title },
    })
}

#[derive(sqlx::FromRow)]
struct Said {
    id: String,
    text: String,
    person: Option<String>,
    actor: String,
    created_at: DateTime<Utc>,
}

/// The latest ones, oldest first.
async fn latest_comments(
    connection: &mut PgConnection,
    organisation_id: &str,
    item: &ItemKey,
    count: i64,
) -> Result<Vec<Said>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, text, person_key AS person, actor, created_at FROM (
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

#[derive(sqlx::FromRow)]
struct Happened {
    at: DateTime<Utc>,
    person: Option<String>,
    actor: String,
    kind: String,
    changes: Value,
}

/// The latest ones, oldest first.
async fn latest_history(
    connection: &mut PgConnection,
    organisation_id: &str,
    item: &ItemKey,
    count: i64,
) -> Result<Vec<Happened>, sqlx::Error> {
    sqlx::query_as(
        "SELECT at, person_key AS person, actor, kind, changes FROM (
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

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
