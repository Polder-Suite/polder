//! Adds an item: `POST /v1/items` and the tool `create_work`.

use crate::{
    domain::{
        cycle::{CycleId, CycleName, State as CycleState},
        history::{Differences, Event},
        item::{self, Description, Fields, ItemKey, Kind, PersonKey, Priority, Title},
        project::{Group, ProjectKey, StatusId, StatusName},
        rank,
    },
    shared::begin_change,
};
use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use chrono::{DateTime, Utc};
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    domain::Key,
    error::ApiError,
    http::{Body, etag},
    mcp::{Tool, parse},
    people::check_people,
    workspaces,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewItem {
    project: String,
    #[serde(rename = "type")]
    kind: Option<Kind>,
    title: String,
    description: Option<String>,
    priority: Option<Priority>,
    /// The key of a person, or `me`.
    assignee: Option<String>,
    services: Option<Vec<String>>,
    cycle: Option<String>,
    /// The id or name of a status. Left out is the first in the group todo.
    status: Option<String>,
}

pub(super) async fn create(
    connection: &mut PgConnection,
    actor: &Actor,
    new: NewItem,
) -> Result<Saved, ApiError> {
    actor.require("items:write")?;
    let organisation = &actor.organisation_id;
    let title = Title::parse("title", &new.title)?;
    let description = item::description(new.description)?;
    let project = open_project(connection, actor, &new.project).await?;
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
        Some(asked) => Some(find_person(connection, actor, asked).await?),
        None => None,
    };
    let services = new.services.unwrap_or_default();
    let services = services_of(connection, actor, services, &mut warnings).await?;
    let cycle = match &new.cycle {
        Some(asked) => Some(open_cycle(connection, organisation, &project.key, asked).await?),
        None => None,
    };
    let (status, status_name) = match &new.status {
        Some(asked) => find_status(connection, organisation, &project.key, asked).await?,
        None => first_todo(connection, organisation, &project.key).await?,
    };
    let fields = Fields {
        kind: new.kind.unwrap_or(Kind::Task),
        title,
        description,
        priority: new.priority.unwrap_or(Priority::Medium),
        assignee,
        services,
        cycle,
        status,
        status_name,
    };
    let number = next_number(connection, organisation, &project).await?;
    let rank = last_rank(connection, organisation, &project.key, &fields.status).await?;
    let key = ItemKey {
        project: project.key,
        number,
    };
    let workspace = &project.workspace;
    insert(connection, actor, workspace, &key, &fields, rank).await?;
    let differences = fields.differences(None);
    remember(
        connection,
        actor,
        workspace,
        &key,
        Event::Created,
        differences,
    )
    .await?;
    let key = key.to_string();
    audit::record(connection, actor, "item.created", &key, json!({})).await?;
    let item = read(connection, actor, &key).await?.into();
    Ok(Saved { item, warnings })
}

async fn insert(
    connection: &mut PgConnection,
    actor: &Actor,
    _workspace: &ChangeableWorkspace,
    key: &ItemKey,
    fields: &Fields,
    rank: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO items
            (organisation_id, project, number, type, title, description, priority, assignee,
             services, cycle, status, rank, created_by, created_actor, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $15)",
    )
    .bind(&actor.organisation_id)
    .bind(&key.project)
    .bind(key.number)
    .bind(fields.kind)
    .bind(&fields.title)
    .bind(&fields.description)
    .bind(fields.priority)
    .bind(&fields.assignee)
    .bind(&fields.services)
    .bind(&fields.cycle)
    .bind(&fields.status)
    .bind(rank)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .execute(connection)
    .await?;
    Ok(())
}

/// The status of an item that is made without one.
async fn first_todo(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
) -> Result<(StatusId, StatusName), sqlx::Error> {
    sqlx::query_as(
        "SELECT id, name FROM statuses
         WHERE organisation_id = $1 AND project = $2 AND grp = 'todo'
         ORDER BY position LIMIT 1",
    )
    .bind(organisation_id)
    .bind(project)
    .fetch_one(connection)
    .await
}

/// Gives out the number of a new item. In a transaction of `begin_change`.
async fn next_number(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &Open,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar(
        "UPDATE projects SET last_item = last_item + 1
         WHERE organisation_id = $1 AND key = $2 RETURNING last_item",
    )
    .bind(organisation_id)
    .bind(&project.key)
    .fetch_one(connection)
    .await
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(new): Body<NewItem>,
) -> Result<impl IntoResponse, ApiError> {
    let mut transaction = begin_change(&pool, &actor).await?;
    let saved = create(&mut transaction, &actor, new).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, etag(saved.item.version), Json(saved)))
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "create_work",
        description: "Add an item. looks_like lists open items that may be the same: \
                      check them before adding more.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "project": text("For example PAY"),
                "title": text("Short, at most 200 characters"),
                "description": text("Markdown"),
                "type": choice(&["task", "bug", "story"]),
                "priority": choice(&["urgent", "high", "medium", "low"]),
                "assignee": text("The key of a person, or me"),
                "services": { "type": "array", "items": { "type": "string" },
                    "description": "Keys of services, such as checkout-api" },
                "cycle": text("The id of a cycle"),
                "status": text("Name or id of a status"),
            },
            "required": ["project", "title"],
        }),
        read_only: false,
    }
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let new = parse(arguments)?;
    let mut transaction = begin_change(pool, actor).await?;
    let saved = create(&mut transaction, actor, new).await?;
    transaction.commit().await?;
    let mut answer = summary(&saved.item);
    answer["warnings"] = json!(saved.warnings);
    // The item is made, so a failing search must not make the caller try again.
    match looks_like(pool, actor, &saved.item).await {
        Ok(found) => answer["looks_like"] = json!(found),
        Err(error) => {
            answer["looks_like"] = json!([]);
            if let Some(warnings) = answer["warnings"].as_array_mut() {
                let warning = "Could not look for items that look the same";
                warnings.push(json!(format!("{warning}: {}", error.title)));
            }
        }
    }
    Ok(answer)
}

/// Open items of the project that may be the same.
async fn looks_like(pool: &PgPool, actor: &Actor, item: &Item) -> Result<Vec<Value>, ApiError> {
    // The one who may add may not be allowed to read.
    if actor.require("items:read").is_err() {
        return Ok(Vec::new());
    }
    let mut connection = pool.acquire().await?;
    let found = with_a_title_like(&mut connection, &actor.organisation_id, item).await?;
    let mut items = Vec::new();
    for key in found {
        let row = read(&mut connection, actor, &key).await?;
        items.push(summary(&row.into()));
    }
    Ok(items)
}

/// The keys of up to 5 open items of the project that share at least half of the words
/// of the title. Words are compared by their English stem, with the full text search that
/// is part of every Postgres.
async fn with_a_title_like(
    connection: &mut PgConnection,
    organisation_id: &str,
    item: &Item,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "WITH asked AS (SELECT tsvector_to_array(to_tsvector('english', $4)) AS words)
         SELECT i.project || '-' || i.number
         FROM items i
         JOIN statuses s ON s.id = i.status
         CROSS JOIN asked
         CROSS JOIN LATERAL (
            SELECT count(*) AS shared
            FROM unnest(tsvector_to_array(to_tsvector('english', i.title))) AS word
            WHERE word = ANY(asked.words)) AS overlap
         WHERE i.organisation_id = $1 AND i.project = $2 AND i.number <> $3 AND s.grp <> 'done'
           AND overlap.shared > 0 AND overlap.shared * 2 >= cardinality(asked.words)
         ORDER BY overlap.shared DESC, i.seq DESC LIMIT 5",
    )
    .bind(organisation_id)
    .bind(&item.key.project)
    .bind(item.key.number)
    .bind(&item.title)
    .fetch_all(connection)
    .await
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

/// An item with what the caller should know about how it was saved.
#[derive(Serialize)]
pub(super) struct Saved {
    #[serde(flatten)]
    pub item: Item,
    pub warnings: Vec<String>,
}

/// Who gets an item: the key of a person, or `me`.
async fn find_person(
    connection: &mut PgConnection,
    actor: &Actor,
    asked: String,
) -> Result<PersonKey, ApiError> {
    if asked == "me" {
        return Ok(PersonKey::known(actor.person()?.to_owned()));
    }
    check_people(
        connection,
        &actor.organisation_id,
        std::slice::from_ref(&asked),
    )
    .await?;
    Ok(PersonKey::known(asked))
}

/// The services that no item has that the actor can see.
async fn new_services(
    connection: &mut PgConnection,
    actor: &Actor,
    services: &[Key],
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT asked FROM unnest($2::text[]) AS asked
         WHERE NOT EXISTS
            (SELECT 1 FROM items i
             JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
             WHERE i.organisation_id = $1 AND asked = ANY(i.services)
               AND ($3::text[] IS NULL OR p.workspace_id = ANY($3)))",
    )
    .bind(&actor.organisation_id)
    .bind(services)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// Keeps the keys that can be keys, and says what looks wrong. Never refuses a
/// service Work does not know: there is no list of services here.
async fn services_of(
    connection: &mut PgConnection,
    actor: &Actor,
    asked: Vec<String>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Key>, ApiError> {
    let services = item::services(asked, warnings)?;
    for service in new_services(connection, actor, &services).await? {
        warnings.push(format!(
            "No other item has the service {service}. Check the spelling."
        ));
    }
    Ok(services)
}

/// The rank after the last card of a column.
async fn last_rank(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
    status: &StatusId,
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

/// A project that the actor may add to.
pub(super) struct Open {
    pub key: ProjectKey,
    pub workspace: ChangeableWorkspace,
}

/// Refuses a project that the actor cannot see or change, or whose workspace takes
/// nothing new.
async fn open_project(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Open, ApiError> {
    let found: Option<(ProjectKey, String)> = sqlx::query_as(
        "SELECT key, workspace_id FROM projects WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(&mut *connection)
    .await?;
    let (project, workspace_id) = found.ok_or_else(|| unknown_project(key))?;
    let workspace = actor.changeable_workspace(Some(&workspace_id))?;
    workspaces::check_open_id(connection, &actor.organisation_id, &workspace_id).await?;
    Ok(Open {
        key: project,
        workspace,
    })
}

fn unknown_project(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no project {key}"),
        "Find it with GET /v1/projects, or create it with PUT /v1/projects/{key}",
    )
}

/// A status, asked for by id or name.
async fn find_status(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
    asked: &str,
) -> Result<(StatusId, StatusName), ApiError> {
    let found = sqlx::query_as(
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

/// The cycle must be able to take items.
async fn open_cycle(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
    id: &str,
) -> Result<CycleId, ApiError> {
    let found: Option<(CycleId, CycleName, CycleState)> = sqlx::query_as(
        "SELECT id, name, state FROM cycles
         WHERE organisation_id = $1 AND project = $2 AND id = $3",
    )
    .bind(organisation_id)
    .bind(project)
    .bind(id)
    .fetch_optional(connection)
    .await?;
    let (cycle, name, state) = found.ok_or_else(|| {
        ApiError::invalid(
            format!("{project} has no cycle {id}"),
            format!("Find it with GET /v1/projects/{project}/cycles, or leave cycle out"),
        )
    })?;
    if state == CycleState::Completed {
        return Err(ApiError::conflict(
            "cycle_completed",
            format!("The cycle {name} is completed"),
            format!(
                "Use a cycle that is not completed, or plan one with \
                 POST /v1/projects/{project}/cycles"
            ),
        ));
    }
    Ok(cycle)
}

/// Part of the change that it is about, in the same transaction.
async fn remember(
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
    .bind(differences.into_value())
    .execute(connection)
    .await?;
    Ok(())
}

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn choice(values: &[&str]) -> Value {
    json!({ "type": "string", "enum": values })
}
