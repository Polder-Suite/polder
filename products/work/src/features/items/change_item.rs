//! Changes the fields of an item: `PATCH /v1/items/{key}`.

use crate::{
    domain::{
        cycle::{CycleId, CycleName, State as CycleState},
        history::{Differences, Event},
        item::{self, Description, Fields, ItemKey, Kind, PersonKey, Priority, Title, not_null},
        project::{Group, ProjectKey, StatusId, StatusName},
        rank,
    },
    shared::{begin_change, nullable},
};
use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    domain::Key,
    error::ApiError,
    http::{Body, check_version, etag},
    people::check_people,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

macro_rules! select_items {
    () => {
        "SELECT i.project, i.number, i.type, i.title, i.description, i.priority,
            i.assignee, i.services, i.cycle, s.name AS status, i.status AS status_id,
            s.grp AS status_group, i.created_by, i.created_actor, i.created_at, i.updated_at,
            i.version, i.rank, w.key AS workspace, p.workspace_id
         FROM items i
         JOIN statuses s ON s.id = i.status
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         JOIN workspaces w ON w.id = p.workspace_id"
    };
}

/// Only what is sent changes. Null clears.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Changes {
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

/// Changes fields, and the status when `status` is given, which puts the item at
/// the end of that column. The caller has checked the version.
pub(super) async fn change(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
    new: Changes,
    status: Option<&str>,
) -> Result<Saved, ApiError> {
    changer(actor)?;
    let organisation = &actor.organisation_id;
    let old = read(connection, actor, key).await?;
    let workspace = actor.changeable_workspace(Some(&old.workspace_id))?;
    let item = old.key();
    let mut after = old.fields.clone();
    let mut rank = old.rank;
    let mut warnings = Vec::new();
    if let Some(kind) = new.kind {
        after.kind = not_null("type", kind)?;
    }
    if let Some(title) = new.title {
        after.title = Title::parse("title", &not_null("title", title)?)?;
    }
    if let Some(description) = new.description {
        after.description = item::description(description)?;
    }
    if let Some(priority) = new.priority {
        after.priority = not_null("priority", priority)?;
    }
    if let Some(assignee) = new.assignee {
        after.assignee = match assignee {
            Some(asked) => Some(find_person(connection, actor, asked).await?),
            None => None,
        };
    }
    if let Some(services) = new.services {
        let services = services.unwrap_or_default();
        after.services = services_of(connection, actor, services, &mut warnings).await?;
    }
    if let Some(cycle) = new.cycle {
        let current = old.fields.cycle.as_ref().map(CycleId::as_str);
        after.cycle = match cycle.as_deref() {
            None => None,
            // It can stay in a cycle that is completed by now.
            asked if asked == current => after.cycle,
            Some(asked) => Some(open_cycle(connection, organisation, &item.project, asked).await?),
        };
    }
    if let Some(asked) = status {
        let (id, name) = find_status(connection, organisation, &item.project, asked).await?;
        if id != old.fields.status {
            rank = last_rank(connection, organisation, &item.project, &id).await?;
            after.status = id;
            after.status_name = name;
        }
    }
    let differences = after.differences(Some(&old.fields));
    if !differences.is_empty() {
        update(connection, organisation, &workspace, &item, &after, rank).await?;
        let fields = json!({ "fields": differences.fields() });
        audit::record(connection, actor, "item.changed", key, fields).await?;
        remember(
            connection,
            actor,
            &workspace,
            &item,
            Event::Changed,
            differences,
        )
        .await?;
    }
    let item = read(connection, actor, key).await?.into();
    Ok(Saved { item, warnings })
}

async fn update(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    key: &ItemKey,
    fields: &Fields,
    rank: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE items SET type = $4, title = $5, description = $6, priority = $7,
             assignee = $8, services = $9, cycle = $10, status = $11, rank = $12,
             updated_at = $13, version = version + 1
         WHERE organisation_id = $1 AND project = $2 AND number = $3",
    )
    .bind(organisation_id)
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
    .bind(Utc::now())
    .execute(connection)
    .await?;
    Ok(())
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(changes): Body<Changes>,
) -> Result<impl IntoResponse, ApiError> {
    changer(&actor)?;
    let mut transaction = begin_change(&pool, &actor).await?;
    let current = read(&mut transaction, &actor, &key).await?;
    check_version(&headers, Some(current.version))?;
    let saved = change(&mut transaction, &actor, &key, changes, None).await?;
    transaction.commit().await?;
    Ok((etag(saved.item.version), Json(saved)))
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
    pub(crate) rank: i64,
    workspace: String,
    pub workspace_id: String,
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

/// Who may change what exists: a person, or an agent acting for one.
fn changer(actor: &Actor) -> Result<(), ApiError> {
    actor.require("items:write")?;
    actor.person()?;
    Ok(())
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
