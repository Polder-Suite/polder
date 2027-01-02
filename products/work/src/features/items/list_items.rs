//! Lists items: `GET /v1/items` and the tool `find_work`.

use crate::{
    domain::{
        cycle::CycleId,
        item::{Description, Fields, ItemKey, Kind, PersonKey, Priority, Search, Title},
        project::{Group, ProjectKey, StatusId, StatusName},
    },
    shared::{Page, cursor, limit, page},
};
use axum::{Json, extract::State};
use chrono::{DateTime, Utc};
use polder_core::{
    auth::Actor,
    domain::Key,
    error::ApiError,
    http::Query,
    mcp::{Tool, parse},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

macro_rules! select_items {
    () => {
        "SELECT i.seq, i.project, i.number, i.type, i.title, i.description, i.priority,
            i.assignee, i.services, i.cycle, s.name AS status, i.status AS status_id,
            s.grp AS status_group, i.created_by, i.created_actor, i.created_at, i.updated_at,
            i.version, w.key AS workspace
         FROM items i
         JOIN statuses s ON s.id = i.status
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         JOIN workspaces w ON w.id = p.workspace_id"
    };
}

#[derive(Deserialize, Default)]
pub(super) struct Filter {
    /// The key of a workspace.
    workspace: Option<String>,
    project: Option<String>,
    status_group: Option<Group>,
    /// The id or name of a status.
    status: Option<String>,
    /// The key of a person, `me` or `none`.
    assignee: Option<String>,
    #[serde(rename = "type")]
    kind: Option<Kind>,
    priority: Option<Priority>,
    service: Option<String>,
    /// The id of a cycle, or `none`.
    cycle: Option<String>,
    /// Part of the title or key.
    q: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

/// Newest first, in the order they were made. The cursor stays valid when
/// items are changed or deleted.
async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Item>, ApiError> {
    actor.require("items:read")?;
    let assignee = match filter.assignee.as_deref() {
        Some("me") => Some(actor.person()?.to_owned()),
        other => other.map(str::to_owned),
    };
    let q = filter.q.map(|q| Search::parse("q", q)).transpose()?;
    let limit = limit(filter.limit);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace_id = workspaces::filter(&mut connection, actor, asked).await?;
    let wanted = Wanted {
        workspace_id,
        project: filter.project,
        status_group: filter.status_group,
        status: filter.status,
        assignee,
        kind: filter.kind,
        priority: filter.priority,
        service: filter.service,
        cycle: filter.cycle,
        q,
        before: cursor(filter.cursor.as_deref())?,
    };
    let rows = list(&mut connection, actor, &wanted, limit + 1).await?;
    let rows = page(rows, limit, |row| row.seq.to_string());
    Ok(Page {
        items: rows.items.into_iter().map(Item::from).collect(),
        next_cursor: rows.next_cursor,
    })
}

/// What a list keeps. An empty field keeps everything.
struct Wanted {
    workspace_id: Option<String>,
    project: Option<String>,
    status_group: Option<Group>,
    status: Option<String>,
    assignee: Option<String>,
    kind: Option<Kind>,
    priority: Option<Priority>,
    service: Option<String>,
    cycle: Option<String>,
    q: Option<Search>,
    /// Only what was made before the item with this number in the order of making.
    before: Option<i64>,
}

/// Newest first, in the order they were made.
async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    wanted: &Wanted,
    count: i64,
) -> Result<Vec<Row>, sqlx::Error> {
    sqlx::query_as(concat!(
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
    .bind(&wanted.project)
    .bind(wanted.status_group)
    .bind(&wanted.status)
    .bind(&wanted.assignee)
    .bind(wanted.kind)
    .bind(wanted.priority)
    .bind(&wanted.service)
    .bind(&wanted.cycle)
    .bind(&wanted.q)
    .bind(wanted.before)
    .bind(count)
    .bind(&wanted.workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Item>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "find_work",
        description: "Is there already an item for this? Newest first.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "q": text("Part of the title or key"),
                "workspace": text("The key of a workspace. Leave it out for all of them."),
                "project": text("For example PAY"),
                "status_group": choice(&["todo", "doing", "done"]),
                "assignee": text("The key of a person, me or none"),
                "type": choice(&["task", "bug", "story"]),
                "priority": choice(&["urgent", "high", "medium", "low"]),
                "service": text("For example checkout-api"),
                "cursor": text("next_cursor of the last answer"),
            },
        }),
        read_only: true,
    }
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let page = find(pool, actor, parse(arguments)?).await?;
    let items: Vec<Value> = page.items.iter().map(summary).collect();
    Ok(json!({ "items": items, "next_cursor": page.next_cursor }))
}

#[derive(Debug, sqlx::FromRow)]
pub(super) struct Row {
    pub(crate) seq: i64,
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

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn choice(values: &[&str]) -> Value {
    json!({ "type": "string", "enum": values })
}
