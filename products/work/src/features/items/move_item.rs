//! Puts a card in another place: `POST /v1/items/{key}/move`.

use crate::{
    domain::{
        cycle::CycleId,
        history::{Differences, Event},
        item::{Description, Edge, Fields, ItemKey, Kind, Move, PersonKey, Place, Priority, Title},
        project::{Group, ProjectKey, StatusId, StatusName},
        rank,
    },
    shared::begin_change,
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
};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool};

macro_rules! select_items {
    () => {
        "SELECT i.project, i.number, i.type, i.title, i.description, i.priority,
            i.assignee, i.services, i.cycle, s.name AS status, i.status AS status_id,
            s.grp AS status_group, i.created_by, i.created_actor, i.created_at, i.updated_at,
            i.version, w.key AS workspace, p.workspace_id
         FROM items i
         JOIN statuses s ON s.id = i.status
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         JOIN workspaces w ON w.id = p.workspace_id"
    };
}

/// Puts a card in an exact place. The caller has checked the version.
pub(super) async fn place(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
    to: &Move,
) -> Result<Item, ApiError> {
    changer(actor)?;
    let organisation = &actor.organisation_id;
    let wanted = to.place()?;
    let old = read(connection, actor, key).await?;
    let workspace = actor.changeable_workspace(Some(&old.workspace_id))?;
    let item = old.key();
    let project = &item.project;
    let (status, status_name) = match &to.status {
        Some(asked) => find_status(connection, organisation, project, asked).await?,
        None => (old.fields.status.clone(), old.fields.status_name.clone()),
    };
    let same_column = status == old.fields.status;
    // Only a status, and it is already there: it stays in its place.
    if same_column && wanted.is_none() {
        return Ok(old.into());
    }
    let before_move = ranks(connection, organisation, project, &old.fields.status).await?;
    let old_index = before_move
        .iter()
        .position(|(number, _)| *number == item.number)
        .unwrap_or_default();
    let mut column = if same_column {
        before_move
    } else {
        ranks(connection, organisation, project, &status).await?
    };
    column.retain(|(number, _)| *number != item.number);
    let index_of = |anchor: &str| {
        ItemKey::parse(anchor)
            .filter(|anchor| anchor.project == *project)
            .and_then(|anchor| {
                column
                    .iter()
                    .position(|(number, _)| *number == anchor.number)
            })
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
    let index = match wanted {
        Some(Place::After(anchor)) => index_of(anchor)? + 1,
        Some(Place::Before(anchor)) => index_of(anchor)?,
        Some(Place::At(Edge::First)) => 0,
        Some(Place::At(Edge::Last)) | None => column.len(),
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
            numbers.insert(index, item.number);
            let ranks = rank::spread(numbers.len());
            renumber(
                connection,
                organisation,
                &workspace,
                &item,
                &numbers,
                &ranks,
            )
            .await?;
            ranks[index]
        }
    };
    put_in_place(
        connection,
        organisation,
        &workspace,
        &item,
        &status,
        new_rank,
    )
    .await?;
    let mut differences = Differences::default();
    differences.note("status", json!(old.fields.status_name), json!(status_name));
    differences.add("position", json!(old_index + 1), json!(index + 1));
    remember(
        connection,
        actor,
        &workspace,
        &item,
        Event::Moved,
        differences,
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

/// The numbers and ranks of a column in order.
async fn ranks(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
    status: &StatusId,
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

/// Gives the cards with these numbers these ranks, except for `moving`, which
/// [`put_in_place`] moves.
async fn renumber(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    moving: &ItemKey,
    numbers: &[i32],
    ranks: &[i64],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE items i SET rank = new.rank
         FROM unnest($3::integer[], $4::bigint[]) AS new (number, rank)
         WHERE i.organisation_id = $1 AND i.project = $2 AND i.number = new.number
           AND i.number <> $5",
    )
    .bind(organisation_id)
    .bind(&moving.project)
    .bind(numbers)
    .bind(ranks)
    .bind(moving.number)
    .execute(connection)
    .await?;
    Ok(())
}

/// Another place in the same status is not a change of the item itself.
async fn put_in_place(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    key: &ItemKey,
    status: &StatusId,
    rank: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE items SET status = $4, rank = $5,
             updated_at = CASE WHEN status = $4 THEN updated_at ELSE $6 END,
             version = CASE WHEN status = $4 THEN version ELSE version + 1 END
         WHERE organisation_id = $1 AND project = $2 AND number = $3",
    )
    .bind(organisation_id)
    .bind(&key.project)
    .bind(key.number)
    .bind(status)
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
    Body(to): Body<Move>,
) -> Result<impl IntoResponse, ApiError> {
    changer(&actor)?;
    let mut transaction = begin_change(&pool, &actor).await?;
    let current = read(&mut transaction, &actor, &key).await?;
    check_version(&headers, Some(current.version))?;
    let item = place(&mut transaction, &actor, &key, &to).await?;
    transaction.commit().await?;
    Ok((etag(item.version), Json(item)))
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
