//! Items: the tasks, bugs and stories.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use polder_core::{
    audit,
    auth::{Actor, ActorKind},
    error::ApiError,
    http::{Body, Query, check_key, check_version, etag},
    people::check_people,
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, PgPool};

use super::{Page, cursor, cycles, limited, lock_organisation, nullable, page, projects, required};
use crate::{
    next::Priority,
    rank,
    status::{Group, parse_item_key},
};

const MAX_BATCH: usize = 100;
/// The most different items an agent may change in one batch.
const MAX_AGENT_CHANGES: usize = 20;
const MAX_SERVICES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Task,
    Bug,
    Story,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Bug => "bug",
            Self::Story => "story",
        }
    }
}

macro_rules! select_items {
    () => {
        "SELECT i.seq, i.project, i.number, i.type, i.title, i.description, i.priority,
            i.assignee, i.services, i.cycle, s.name AS status, i.status AS status_id,
            s.grp AS status_group, i.created_by, i.created_actor, i.created_at, i.updated_at,
            i.version, i.rank, w.key AS workspace, p.workspace_id
         FROM items i
         JOIN statuses s ON s.id = i.status
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         JOIN workspaces w ON w.id = p.workspace_id"
    };
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Row {
    pub seq: i64,
    pub project: String,
    pub number: i32,
    #[sqlx(rename = "type")]
    kind: String,
    title: String,
    description: Option<String>,
    priority: String,
    assignee: Option<String>,
    services: Vec<String>,
    cycle: Option<String>,
    status: String,
    status_id: String,
    status_group: String,
    created_by: Option<String>,
    created_actor: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    pub version: i32,
    rank: i64,
    workspace: String,
    pub workspace_id: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub key: String,
    pub project: String,
    /// The key of the workspace of its project.
    pub workspace: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub description: Option<String>,
    pub priority: String,
    pub assignee: Option<String>,
    pub services: Vec<String>,
    pub cycle: Option<String>,
    pub status: String,
    pub status_id: String,
    pub status_group: String,
    pub created_by: Option<String>,
    pub created_actor: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub version: i32,
}

impl From<Row> for Item {
    fn from(row: Row) -> Self {
        Self {
            key: format!("{}-{}", row.project, row.number),
            project: row.project,
            workspace: row.workspace,
            kind: row.kind,
            title: row.title,
            description: row.description,
            priority: row.priority,
            assignee: row.assignee,
            services: row.services,
            cycle: row.cycle,
            status: row.status,
            status_id: row.status_id,
            status_group: row.status_group,
            created_by: row.created_by,
            created_actor: row.created_actor,
            created_at: row.created_at,
            updated_at: row.updated_at,
            version: row.version,
        }
    }
}

/// An item with what the caller should know about how it was saved.
#[derive(Serialize)]
pub struct Saved {
    #[serde(flatten)]
    pub item: Item,
    pub warnings: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewItem {
    pub project: String,
    #[serde(rename = "type")]
    kind: Option<Kind>,
    pub title: String,
    description: Option<String>,
    priority: Option<Priority>,
    /// The key of a person, or `me`.
    assignee: Option<String>,
    services: Option<Vec<String>>,
    cycle: Option<String>,
    /// The id or name of a status. Left out is the first in the group todo.
    status: Option<String>,
}

/// Only what is sent changes. Null clears.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Changes {
    #[serde(rename = "type", default, deserialize_with = "nullable")]
    kind: Option<Option<Kind>>,
    #[serde(default, deserialize_with = "nullable")]
    title: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    description: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    priority: Option<Option<Priority>>,
    #[serde(default, deserialize_with = "nullable")]
    assignee: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    services: Option<Option<Vec<String>>>,
    #[serde(default, deserialize_with = "nullable")]
    cycle: Option<Option<String>>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    First,
    Last,
}

/// Where a card goes. At most one of `after`, `before` and `position`.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Move {
    /// The id or name of a status. Left out keeps the current one.
    pub status: Option<String>,
    pub after: Option<String>,
    pub before: Option<String>,
    pub position: Option<Edge>,
}

#[derive(Deserialize, Default)]
pub struct Filter {
    /// The key of a workspace.
    pub workspace: Option<String>,
    pub project: Option<String>,
    pub status_group: Option<Group>,
    /// The id or name of a status.
    pub status: Option<String>,
    /// The key of a person, `me` or `none`.
    pub assignee: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<Kind>,
    pub priority: Option<Priority>,
    pub service: Option<String>,
    /// The id of a cycle, or `none`.
    pub cycle: Option<String>,
    /// Part of the title or key.
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

pub fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items?q={text}",
    )
}

/// The item, when there is one that the actor can see.
pub(crate) async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Row, ApiError> {
    let (project, number) = parse_item_key(key).ok_or_else(|| unknown(key))?;
    let row: Option<Row> = sqlx::query_as(concat!(
        select_items!(),
        " WHERE i.organisation_id = $1 AND i.project = $2 AND i.number = $3
            AND ($4::text[] IS NULL OR p.workspace_id = ANY($4))"
    ))
    .bind(&actor.organisation_id)
    .bind(project)
    .bind(number)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    row.ok_or_else(|| unknown(key))
}

/// Newest first, in the order they were made. The cursor stays valid when
/// items are changed or deleted.
pub async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Item>, ApiError> {
    actor.require("items:read")?;
    let assignee = match filter.assignee.as_deref() {
        Some("me") => Some(actor.person()?.to_owned()),
        other => other.map(str::to_owned),
    };
    if let Some(q) = &filter.q {
        limited("q", q, 200)?;
    }
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    let rows: Vec<Row> = sqlx::query_as(concat!(
        select_items!(),
        " WHERE i.organisation_id = $1
            AND ($2::text IS NULL OR i.project = $2)
            AND ($3::text IS NULL OR s.grp = $3)
            AND ($4::text IS NULL OR i.status = $4 OR lower(s.name) = lower($4))
            AND ($5::text IS NULL OR i.assignee = $5 OR ($5 = 'none' AND i.assignee IS NULL))
            AND ($6::text IS NULL OR i.type = $6)
            AND ($7::text IS NULL OR i.priority = $7)
            AND ($8::text IS NULL OR $8 = ANY(i.services))
            AND ($9::text IS NULL OR i.cycle = $9 OR ($9 = 'none' AND i.cycle IS NULL))
            AND ($10::text IS NULL
                 OR position(lower($10) IN lower(i.project || '-' || i.number)) > 0
                 OR position(lower($10) IN lower(i.title)) > 0)
            AND ($11::bigint IS NULL OR i.seq < $11)
            AND ($13::text IS NULL OR p.workspace_id = $13)
            AND ($14::text[] IS NULL OR p.workspace_id = ANY($14))
          ORDER BY i.seq DESC LIMIT $12"
    ))
    .bind(&actor.organisation_id)
    .bind(filter.project)
    .bind(filter.status_group.map(Group::as_str))
    .bind(filter.status)
    .bind(assignee)
    .bind(filter.kind.map(Kind::as_str))
    .bind(filter.priority.map(Priority::as_str))
    .bind(filter.service)
    .bind(filter.cycle)
    .bind(filter.q)
    .bind(cursor(filter.cursor.as_deref())?)
    .bind(limit + 1)
    .bind(workspace)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    let Page {
        items: rows,
        next_cursor,
    } = page(rows, limit, |row| row.seq.to_string());
    Ok(Page {
        items: rows.into_iter().map(Item::from).collect(),
        next_cursor,
    })
}

/// The cards of one column in order, without descriptions, and how many there are.
pub(crate) async fn column(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &str,
    status: &str,
    cycle: Option<&str>,
    limit: i64,
) -> Result<(Vec<Value>, i64), sqlx::Error> {
    macro_rules! in_column {
        () => {
            " WHERE i.organisation_id = $1 AND i.project = $2 AND i.status = $3
                AND ($4::text IS NULL OR i.cycle = $4 OR ($4 = 'none' AND i.cycle IS NULL))"
        };
    }
    let total: i64 = sqlx::query_scalar(concat!("SELECT count(*) FROM items i", in_column!()))
        .bind(organisation_id)
        .bind(project)
        .bind(status)
        .bind(cycle)
        .fetch_one(&mut *connection)
        .await?;
    let rows: Vec<Row> = sqlx::query_as(concat!(
        select_items!(),
        in_column!(),
        " ORDER BY i.rank LIMIT $5"
    ))
    .bind(organisation_id)
    .bind(project)
    .bind(status)
    .bind(cycle)
    .bind(limit)
    .fetch_all(connection)
    .await?;
    let cards = rows
        .into_iter()
        .map(|row| {
            let mut card = json!(Item::from(row));
            if let Some(card) = card.as_object_mut() {
                card.remove("description");
            }
            card
        })
        .collect();
    Ok((cards, total))
}

pub(crate) async fn remember(
    connection: &mut PgConnection,
    actor: &Actor,
    project: &str,
    number: i32,
    kind: &str,
    changes: Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO item_history
            (organisation_id, project, number, at, person_key, actor, kind, changes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&actor.organisation_id)
    .bind(project)
    .bind(number)
    .bind(Utc::now())
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(kind)
    .bind(changes)
    .execute(connection)
    .await?;
    Ok(())
}

/// Who may change what exists: a person, or an agent acting for one.
fn changer(actor: &Actor) -> Result<(), ApiError> {
    actor.require("items:write")?;
    actor.person()?;
    Ok(())
}

/// The id and name of a status, asked for by id or name.
async fn find_status(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &str,
    asked: &str,
) -> Result<(String, String), ApiError> {
    let found: Option<(String, String)> = sqlx::query_as(
        "SELECT id, name FROM statuses
         WHERE organisation_id = $1 AND project = $2 AND (id = $3 OR lower(name) = lower($3))
         ORDER BY id <> $3 LIMIT 1",
    )
    .bind(organisation_id)
    .bind(project)
    .bind(asked.trim())
    .fetch_optional(connection)
    .await?;
    found.ok_or_else(|| {
        ApiError::invalid(
            format!("{project} has no status {asked:?}"),
            format!("Read the statuses with GET /v1/projects/{project}"),
        )
    })
}

async fn assignee_of(
    connection: &mut PgConnection,
    actor: &Actor,
    asked: String,
) -> Result<String, ApiError> {
    if asked == "me" {
        return Ok(actor.person()?.to_owned());
    }
    check_people(
        connection,
        &actor.organisation_id,
        std::slice::from_ref(&asked),
    )
    .await?;
    Ok(asked)
}

/// Keeps the keys that can be keys, and says what looks wrong. Never refuses a
/// service Work does not know: there is no list of services here.
async fn services_of(
    connection: &mut PgConnection,
    actor: &Actor,
    asked: Vec<String>,
    warnings: &mut Vec<String>,
) -> Result<Vec<String>, ApiError> {
    if asked.len() > MAX_SERVICES {
        return Err(ApiError::invalid(
            "There are too many services",
            format!("Use at most {MAX_SERVICES} services"),
        ));
    }
    let mut services: Vec<String> = Vec::new();
    for service in asked {
        if check_key("service", &service).is_err() {
            let shown: String = service.chars().take(64).collect();
            warnings.push(format!(
                "Left out the service {shown:?}: a key has 1 to 64 lowercase letters, \
                 digits, hyphens or underscores"
            ));
        } else if !services.contains(&service) {
            services.push(service);
        }
    }
    let new: Vec<String> = sqlx::query_scalar(
        "SELECT asked FROM unnest($2::text[]) AS asked
         WHERE NOT EXISTS
            (SELECT 1 FROM items i
             JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
             WHERE i.organisation_id = $1 AND asked = ANY(i.services)
               AND ($3::text[] IS NULL OR p.workspace_id = ANY($3)))",
    )
    .bind(&actor.organisation_id)
    .bind(&services)
    .bind(actor.readable())
    .fetch_all(connection)
    .await?;
    for service in new {
        warnings.push(format!(
            "No other item has the service {service}. Check the spelling."
        ));
    }
    Ok(services)
}

fn description_of(text: Option<String>) -> Result<Option<String>, ApiError> {
    if let Some(text) = &text {
        limited("description", text, 50_000)?;
    }
    Ok(text.filter(|text| !text.is_empty()))
}

/// The rank after the last card of a column.
async fn last_rank(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &str,
    status: &str,
) -> Result<i64, ApiError> {
    let last: Option<i64> = sqlx::query_scalar(
        "SELECT max(rank) FROM items WHERE organisation_id = $1 AND project = $2 AND status = $3",
    )
    .bind(organisation_id)
    .bind(project)
    .bind(status)
    .fetch_one(connection)
    .await?;
    rank::between(last, None).ok_or_else(|| ApiError::internal("a column has no room left"))
}

/// The caller holds the lock of the organisation.
pub(crate) async fn create(
    connection: &mut PgConnection,
    actor: &Actor,
    new: NewItem,
) -> Result<Saved, ApiError> {
    actor.require("items:write")?;
    let organisation = &actor.organisation_id;
    let title = required("title", &new.title, 200)?;
    let description = description_of(new.description)?;
    let project = new.project;
    projects::check_open(connection, actor, &project).await?;
    let mut warnings = Vec::new();
    if new.kind.is_none() {
        warnings.push("No type given, so it is a task".to_owned());
    }
    if new.priority.is_none() {
        warnings.push("No priority given, so it is medium".to_owned());
    }
    if description.is_none() {
        warnings.push("There is no description".to_owned());
    }
    let assignee = match new.assignee {
        Some(asked) => Some(assignee_of(connection, actor, asked).await?),
        None => None,
    };
    let services = new.services.unwrap_or_default();
    let services = services_of(connection, actor, services, &mut warnings).await?;
    if let Some(cycle) = &new.cycle {
        cycles::check_open(connection, organisation, &project, cycle).await?;
    }
    let (status, status_name) = match &new.status {
        Some(asked) => find_status(connection, organisation, &project, asked).await?,
        None => {
            sqlx::query_as(
                "SELECT id, name FROM statuses
                 WHERE organisation_id = $1 AND project = $2 AND grp = 'todo'
                 ORDER BY position LIMIT 1",
            )
            .bind(organisation)
            .bind(&project)
            .fetch_one(&mut *connection)
            .await?
        }
    };
    let number: i32 = sqlx::query_scalar(
        "UPDATE projects SET last_item = last_item + 1
         WHERE organisation_id = $1 AND key = $2 RETURNING last_item",
    )
    .bind(organisation)
    .bind(&project)
    .fetch_one(&mut *connection)
    .await?;
    let rank = last_rank(connection, organisation, &project, &status).await?;
    let kind = new.kind.unwrap_or(Kind::Task);
    let priority = new.priority.unwrap_or(Priority::Medium);
    let now = Utc::now();
    sqlx::query(
        "INSERT INTO items
            (organisation_id, project, number, type, title, description, priority, assignee,
             services, cycle, status, rank, created_by, created_actor, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $15)",
    )
    .bind(organisation)
    .bind(&project)
    .bind(number)
    .bind(kind.as_str())
    .bind(&title)
    .bind(&description)
    .bind(priority.as_str())
    .bind(&assignee)
    .bind(&services)
    .bind(&new.cycle)
    .bind(&status)
    .bind(rank)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(now)
    .execute(&mut *connection)
    .await?;
    let mut changes = Map::new();
    for (field, value) in [
        ("type", json!(kind)),
        ("title", json!(title)),
        ("description", json!(description)),
        ("priority", json!(priority)),
        ("assignee", json!(assignee)),
        ("services", json!(services)),
        ("cycle", json!(new.cycle)),
        ("status", json!(status_name)),
    ] {
        note(&mut changes, field, Value::Null, value);
    }
    remember(
        connection,
        actor,
        &project,
        number,
        "created",
        changes.into(),
    )
    .await?;
    let key = format!("{project}-{number}");
    audit::record(connection, actor, "item.created", &key, json!({})).await?;
    let item = read(connection, actor, &key).await?.into();
    Ok(Saved { item, warnings })
}

fn note(changes: &mut Map<String, Value>, field: &str, from: Value, to: Value) {
    let empty = |value: &Value| value.is_null() || value.as_array().is_some_and(Vec::is_empty);
    if from != to && !(empty(&from) && empty(&to)) {
        changes.insert(field.to_owned(), json!({ "from": from, "to": to }));
    }
}

fn not_null<T>(field: &str, value: Option<T>) -> Result<T, ApiError> {
    value.ok_or_else(|| {
        ApiError::invalid(
            format!("{field} cannot be empty"),
            format!("Send a {field}, or leave it out to keep the current one"),
        )
    })
}

/// Changes fields, and the status when `status` is given, which puts the item at
/// the end of that column. The caller holds the lock of the organisation and has
/// checked the version.
pub(crate) async fn change(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
    new: Changes,
    status: Option<&str>,
) -> Result<Saved, ApiError> {
    changer(actor)?;
    let organisation = &actor.organisation_id;
    let old = read(connection, actor, key).await?;
    actor.require_change(Some(&old.workspace_id))?;
    let mut after = old.clone();
    let mut warnings = Vec::new();
    if let Some(kind) = new.kind {
        after.kind = not_null("type", kind)?.as_str().to_owned();
    }
    if let Some(title) = new.title {
        after.title = required("title", &not_null("title", title)?, 200)?;
    }
    if let Some(description) = new.description {
        after.description = description_of(description)?;
    }
    if let Some(priority) = new.priority {
        after.priority = not_null("priority", priority)?.as_str().to_owned();
    }
    if let Some(assignee) = new.assignee {
        after.assignee = match assignee {
            Some(asked) => Some(assignee_of(connection, actor, asked).await?),
            None => None,
        };
    }
    if let Some(services) = new.services {
        let services = services.unwrap_or_default();
        after.services = services_of(connection, actor, services, &mut warnings).await?;
    }
    if let Some(cycle) = new.cycle {
        if let Some(cycle) = &cycle
            && old.cycle.as_ref() != Some(cycle)
        {
            cycles::check_open(connection, organisation, &old.project, cycle).await?;
        }
        after.cycle = cycle;
    }
    if let Some(asked) = status {
        let (id, name) = find_status(connection, organisation, &old.project, asked).await?;
        if id != old.status_id {
            after.rank = last_rank(connection, organisation, &old.project, &id).await?;
            after.status_id = id;
            after.status = name;
        }
    }
    let mut changes = Map::new();
    note(&mut changes, "type", json!(old.kind), json!(after.kind));
    note(&mut changes, "title", json!(old.title), json!(after.title));
    note(
        &mut changes,
        "description",
        json!(old.description),
        json!(after.description),
    );
    note(
        &mut changes,
        "priority",
        json!(old.priority),
        json!(after.priority),
    );
    note(
        &mut changes,
        "assignee",
        json!(old.assignee),
        json!(after.assignee),
    );
    note(
        &mut changes,
        "services",
        json!(old.services),
        json!(after.services),
    );
    note(&mut changes, "cycle", json!(old.cycle), json!(after.cycle));
    note(
        &mut changes,
        "status",
        json!(old.status),
        json!(after.status),
    );
    if !changes.is_empty() {
        sqlx::query(
            "UPDATE items SET type = $4, title = $5, description = $6, priority = $7,
                 assignee = $8, services = $9, cycle = $10, status = $11, rank = $12,
                 updated_at = $13, version = version + 1
             WHERE organisation_id = $1 AND project = $2 AND number = $3",
        )
        .bind(organisation)
        .bind(&old.project)
        .bind(old.number)
        .bind(&after.kind)
        .bind(&after.title)
        .bind(&after.description)
        .bind(&after.priority)
        .bind(&after.assignee)
        .bind(&after.services)
        .bind(&after.cycle)
        .bind(&after.status_id)
        .bind(after.rank)
        .bind(Utc::now())
        .execute(&mut *connection)
        .await?;
        let fields: Vec<&String> = changes.keys().collect();
        audit::record(
            connection,
            actor,
            "item.changed",
            key,
            json!({ "fields": fields }),
        )
        .await?;
        remember(
            connection,
            actor,
            &old.project,
            old.number,
            "changed",
            changes.into(),
        )
        .await?;
    }
    let item = read(connection, actor, key).await?.into();
    Ok(Saved { item, warnings })
}

/// The numbers and ranks of a column in order.
async fn ranks(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &str,
    status: &str,
) -> Result<Vec<(i32, i64)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT number, rank FROM items
         WHERE organisation_id = $1 AND project = $2 AND status = $3 ORDER BY rank",
    )
    .bind(organisation_id)
    .bind(project)
    .bind(status)
    .fetch_all(connection)
    .await
}

/// Puts a card in an exact place. The caller holds the lock of the organisation
/// and has checked the version.
pub(crate) async fn place(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
    to: Move,
) -> Result<Item, ApiError> {
    changer(actor)?;
    let organisation = &actor.organisation_id;
    let places = [
        to.after.is_some(),
        to.before.is_some(),
        to.position.is_some(),
    ];
    let places = places.into_iter().filter(|given| *given).count();
    if places > 1 || (places == 0 && to.status.is_none()) {
        return Err(ApiError::invalid(
            "The move does not say clearly where to",
            "Send status, and at most one of after, before and position (first or last)",
        ));
    }
    let old = read(connection, actor, key).await?;
    actor.require_change(Some(&old.workspace_id))?;
    let project = &old.project;
    let (status, status_name) = match &to.status {
        Some(asked) => find_status(connection, organisation, project, asked).await?,
        None => (old.status_id.clone(), old.status.clone()),
    };
    let same_column = status == old.status_id;
    // Only a status, and it is already there: it stays in its place.
    if same_column && places == 0 {
        return Ok(old.into());
    }
    let before_move = ranks(connection, organisation, project, &old.status_id).await?;
    let old_index = before_move
        .iter()
        .position(|(number, _)| *number == old.number)
        .unwrap_or_default();
    let mut column = if same_column {
        before_move
    } else {
        ranks(connection, organisation, project, &status).await?
    };
    column.retain(|(number, _)| *number != old.number);
    let index_of = |anchor: &str| {
        parse_item_key(anchor)
            .filter(|(anchor_project, _)| anchor_project == project)
            .and_then(|(_, anchor)| column.iter().position(|(number, _)| *number == anchor))
            .ok_or_else(|| {
                ApiError::conflict(
                    "not_in_that_status",
                    format!("{anchor} is not another item in {status_name} of {project}"),
                    format!(
                        "Read the board again with GET /v1/projects/{project}/board and use a \
                         card of that column, or send position first or last"
                    ),
                )
            })
    };
    let index = if let Some(anchor) = &to.after {
        index_of(anchor)? + 1
    } else if let Some(anchor) = &to.before {
        index_of(anchor)?
    } else if to.position == Some(Edge::First) {
        0
    } else {
        column.len()
    };
    if same_column && index == old_index {
        return Ok(old.into());
    }
    let previous = index.checked_sub(1).map(|i| column[i].1);
    let following = column.get(index).map(|(_, rank)| *rank);
    let new_rank = match rank::between(previous, following) {
        Some(rank) => rank,
        None => {
            // No room left there, so the whole column is numbered again.
            let mut numbers: Vec<i32> = column.iter().map(|(number, _)| *number).collect();
            numbers.insert(index, old.number);
            let ranks = rank::spread(numbers.len());
            sqlx::query(
                "UPDATE items i SET rank = new.rank
                 FROM unnest($3::integer[], $4::bigint[]) AS new (number, rank)
                 WHERE i.organisation_id = $1 AND i.project = $2 AND i.number = new.number
                   AND i.number <> $5",
            )
            .bind(organisation)
            .bind(project)
            .bind(&numbers)
            .bind(&ranks)
            .bind(old.number)
            .execute(&mut *connection)
            .await?;
            ranks[index]
        }
    };
    sqlx::query(
        "UPDATE items SET status = $4, rank = $5,
             updated_at = CASE WHEN status = $4 THEN updated_at ELSE $6 END,
             version = CASE WHEN status = $4 THEN version ELSE version + 1 END
         WHERE organisation_id = $1 AND project = $2 AND number = $3",
    )
    .bind(organisation)
    .bind(project)
    .bind(old.number)
    .bind(&status)
    .bind(new_rank)
    .bind(Utc::now())
    .execute(&mut *connection)
    .await?;
    let mut changes = Map::new();
    note(
        &mut changes,
        "status",
        json!(old.status),
        json!(status_name),
    );
    changes.insert(
        "position".to_owned(),
        json!({ "from": old_index + 1, "to": index + 1 }),
    );
    remember(
        connection,
        actor,
        project,
        old.number,
        "moved",
        changes.into(),
    )
    .await?;
    audit::record(
        connection,
        actor,
        "item.moved",
        key,
        json!({ "status": status_name, "position": index + 1 }),
    )
    .await?;
    Ok(read(connection, actor, key).await?.into())
}

/// Moves what is not done from one cycle to another, or to the backlog.
pub(crate) async fn carry_over(
    connection: &mut PgConnection,
    actor: &Actor,
    project: &str,
    from: &str,
    to: Option<&str>,
) -> Result<Vec<String>, ApiError> {
    let mut numbers: Vec<i32> = sqlx::query_scalar(
        "UPDATE items i SET cycle = $4, updated_at = now(), version = version + 1
         FROM statuses s
         WHERE i.organisation_id = $1 AND i.project = $2 AND i.cycle = $3
           AND s.id = i.status AND s.grp <> 'done'
         RETURNING i.number",
    )
    .bind(&actor.organisation_id)
    .bind(project)
    .bind(from)
    .bind(to)
    .fetch_all(&mut *connection)
    .await?;
    numbers.sort_unstable();
    for number in &numbers {
        let changes = json!({ "cycle": { "from": from, "to": to } });
        remember(connection, actor, project, *number, "changed", changes).await?;
    }
    Ok(numbers
        .into_iter()
        .map(|number| format!("{project}-{number}"))
        .collect())
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Item>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("items:read")?;
    let mut connection = pool.acquire().await?;
    let item = Item::from(read(&mut connection, &actor, &key).await?);
    Ok((etag(item.version), Json(item)))
}

pub async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(new): Body<NewItem>,
) -> Result<impl IntoResponse, ApiError> {
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let saved = create(&mut transaction, &actor, new).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, etag(saved.item.version), Json(saved)))
}

pub async fn patch(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(changes): Body<Changes>,
) -> Result<impl IntoResponse, ApiError> {
    changer(&actor)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let current = read(&mut transaction, &actor, &key).await?;
    check_version(&headers, Some(current.version))?;
    let saved = change(&mut transaction, &actor, &key, changes, None).await?;
    transaction.commit().await?;
    Ok((etag(saved.item.version), Json(saved)))
}

pub async fn post_move(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(to): Body<Move>,
) -> Result<impl IntoResponse, ApiError> {
    changer(&actor)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let current = read(&mut transaction, &actor, &key).await?;
    check_version(&headers, Some(current.version))?;
    let item = place(&mut transaction, &actor, &key, to).await?;
    transaction.commit().await?;
    Ok((etag(item.version), Json(item)))
}

pub async fn delete(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    changer(&actor)?;
    actor.refuse_agent()?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let item = read(&mut transaction, &actor, &key).await?;
    actor.require_change(Some(&item.workspace_id))?;
    check_version(&headers, Some(item.version))?;
    sqlx::query("DELETE FROM items WHERE organisation_id = $1 AND project = $2 AND number = $3")
        .bind(&actor.organisation_id)
        .bind(&item.project)
        .bind(item.number)
        .execute(&mut *transaction)
        .await?;
    let changes = json!({ "title": { "from": item.title, "to": null } });
    remember(
        &mut transaction,
        &actor,
        &item.project,
        item.number,
        "deleted",
        changes,
    )
    .await?;
    audit::record(&mut transaction, &actor, "item.deleted", &key, json!({})).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    /// Read one by one, so that a mistake can name its place.
    operations: Vec<Value>,
}

enum Operation {
    Create(NewItem),
    Update {
        key: String,
        version: Option<i32>,
        status: Option<String>,
        changes: Changes,
    },
}

fn invalid_operation(error: serde_json::Error) -> ApiError {
    ApiError::invalid(
        error.to_string(),
        "Each operation is {\"create\": {...}} or {\"update\": {\"key\": \"PAY-1\", ...}}",
    )
}

/// Takes a field that is not one of [`Changes`] out of an update.
pub(crate) fn take<T: serde::de::DeserializeOwned>(
    fields: &mut Map<String, Value>,
    name: &str,
) -> Result<Option<T>, ApiError> {
    fields
        .remove(name)
        .map(serde_json::from_value::<Option<T>>)
        .transpose()
        .map(Option::flatten)
        .map_err(|error| ApiError::invalid(format!("{name}: {error}"), "Check the value"))
}

fn operation(value: Value) -> Result<Operation, ApiError> {
    let mut object: Map<String, Value> =
        serde_json::from_value(value).map_err(invalid_operation)?;
    let create = object.remove("create");
    let update = object.remove("update");
    match (create, update, object.is_empty()) {
        (Some(new), None, true) => serde_json::from_value(new)
            .map(Operation::Create)
            .map_err(invalid_operation),
        (None, Some(update), true) => {
            let mut fields: Map<String, Value> =
                serde_json::from_value(update).map_err(invalid_operation)?;
            let key = take(&mut fields, "key")?;
            let version = take(&mut fields, "version")?;
            let status = take(&mut fields, "status")?;
            Ok(Operation::Update {
                key: not_null("key", key)?,
                version,
                status,
                changes: serde_json::from_value(fields.into()).map_err(invalid_operation)?,
            })
        }
        _ => Err(ApiError::invalid(
            "An operation is one create or one update",
            "Send {\"create\": {...}} or {\"update\": {\"key\": \"PAY-1\", ...}}",
        )),
    }
}

async fn run(
    connection: &mut PgConnection,
    actor: &Actor,
    operation: Operation,
) -> Result<Saved, ApiError> {
    match operation {
        Operation::Create(new) => create(connection, actor, new).await,
        Operation::Update {
            key,
            version,
            status,
            changes,
        } => {
            changer(actor)?;
            if let Some(version) = version {
                let current = read(connection, actor, &key).await?;
                if current.version != version {
                    return Err(ApiError::new(
                        StatusCode::PRECONDITION_FAILED,
                        "changed_by_someone_else",
                        format!("{key} was changed after you read it"),
                        "Read it again and send its new version",
                    ));
                }
            }
            change(connection, actor, &key, changes, status.as_deref()).await
        }
    }
}

/// The error answer with the place of the operation that failed.
fn at(index: usize, mut error: ApiError) -> Response {
    error.title = format!("Operation {index}: {}", error.title);
    let mut body = error.body();
    body["index"] = json!(index);
    (
        error.status,
        [("content-type", "application/problem+json")],
        body.to_string(),
    )
        .into_response()
}

/// All or nothing: the first operation that fails undoes the ones before it.
pub async fn batch(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(batch): Body<Batch>,
) -> Result<Response, ApiError> {
    actor.require("items:write")?;
    if batch.operations.is_empty() || batch.operations.len() > MAX_BATCH {
        return Err(ApiError::invalid(
            format!("A batch has 1 to {MAX_BATCH} operations"),
            "Split it in smaller batches",
        ));
    }
    let mut operations = Vec::new();
    for (index, value) in batch.operations.into_iter().enumerate() {
        match operation(value) {
            Ok(operation) => operations.push(operation),
            Err(error) => return Ok(at(index, error)),
        }
    }
    if actor.kind == ActorKind::Agent {
        let mut changed: Vec<&str> = operations
            .iter()
            .filter_map(|operation| match operation {
                Operation::Update { key, .. } => Some(key.as_str()),
                Operation::Create(_) => None,
            })
            .collect();
        changed.sort_unstable();
        changed.dedup();
        if changed.len() > MAX_AGENT_CHANGES {
            return Err(ApiError::forbidden(
                "agent_not_allowed",
                format!("An agent cannot change more than {MAX_AGENT_CHANGES} items at once"),
                "Change fewer items, or ask the person you act for to do it",
            ));
        }
    }
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let mut saved = Vec::new();
    for (index, operation) in operations.into_iter().enumerate() {
        match run(&mut transaction, &actor, operation).await {
            Ok(item) => saved.push(item),
            Err(error) if error.status.is_server_error() => return Err(error),
            // Dropping the transaction undoes everything.
            Err(error) => return Ok(at(index, error)),
        }
    }
    transaction.commit().await?;
    Ok(Json(json!({ "items": saved })).into_response())
}
