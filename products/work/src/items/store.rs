//! The queries on items. Everything that writes is in a transaction of `begin_change`.

use chrono::{DateTime, Utc};
use polder_core::{
    access::ChangeableWorkspace, auth::Actor, domain::Key, error::ApiError, people::check_people,
};
use serde::Serialize;
use sqlx::PgConnection;

use super::{
    domain::{Description, Fields, ItemKey, Kind, PersonKey, Priority, Search, Title},
    next::Candidate,
    rank, unknown,
};
use crate::{
    cycles::CycleId,
    projects::{Group, ProjectKey, StatusId, StatusName},
};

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

#[derive(Debug, sqlx::FromRow)]
pub(crate) struct Row {
    pub(super) seq: i64,
    project: ProjectKey,
    number: i32,
    #[sqlx(flatten)]
    pub(super) fields: Fields,
    status_group: Group,
    created_by: Option<String>,
    created_actor: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    pub(super) version: i32,
    pub(super) rank: i64,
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
pub(crate) struct Item {
    pub(super) key: ItemKey,
    project: ProjectKey,
    /// The key of the workspace of its project.
    pub(super) workspace: String,
    #[serde(rename = "type")]
    pub(super) kind: Kind,
    pub(super) title: Title,
    pub(super) description: Option<Description>,
    pub(super) priority: Priority,
    pub(super) assignee: Option<PersonKey>,
    pub(super) services: Vec<Key>,
    pub(super) cycle: Option<CycleId>,
    pub(super) status: StatusName,
    status_id: StatusId,
    pub(super) status_group: Group,
    created_by: Option<String>,
    created_actor: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    pub(super) version: i32,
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
pub(crate) async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Row, ApiError> {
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

/// What a list keeps. An empty field keeps everything.
pub(super) struct Wanted {
    pub workspace_id: Option<String>,
    pub project: Option<String>,
    pub status_group: Option<Group>,
    pub status: Option<String>,
    pub assignee: Option<String>,
    pub kind: Option<Kind>,
    pub priority: Option<Priority>,
    pub service: Option<String>,
    pub cycle: Option<String>,
    pub q: Option<Search>,
    /// Only what was made before the item with this number in the order of making.
    pub before: Option<i64>,
}

/// Newest first, in the order they were made.
pub(super) async fn list(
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

/// The first items of one column in order, and how many there are. `cycle` is the id of
/// one, or `none`.
pub(crate) async fn column(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
    status: &StatusId,
    cycle: Option<&str>,
    limit: i64,
) -> Result<(Vec<Item>, i64), sqlx::Error> {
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
    Ok((rows.into_iter().map(Item::from).collect(), total))
}

/// Who gets an item: the key of a person, or `me`.
pub(super) async fn find_person(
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
pub(super) async fn new_services(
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

/// The rank after the last card of a column.
pub(super) async fn last_rank(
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

/// The numbers and ranks of a column in order.
pub(super) async fn ranks(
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

pub(super) async fn insert(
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

pub(super) async fn update(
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

/// Gives the cards with these numbers these ranks, except for `moving`, which
/// [`put_in_place`] moves.
pub(super) async fn renumber(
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
pub(super) async fn put_in_place(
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

pub(super) async fn delete(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    key: &ItemKey,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM items WHERE organisation_id = $1 AND project = $2 AND number = $3")
        .bind(organisation_id)
        .bind(&key.project)
        .bind(key.number)
        .execute(connection)
        .await?;
    Ok(())
}

/// Moves what is not done to another cycle, or to none, and returns the numbers.
pub(super) async fn change_cycle(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    project: &ProjectKey,
    from: &CycleId,
    to: Option<&CycleId>,
) -> Result<Vec<i32>, sqlx::Error> {
    sqlx::query_scalar(
        "UPDATE items i SET cycle = $4, updated_at = now(), version = version + 1
         FROM statuses s
         WHERE i.organisation_id = $1 AND i.project = $2 AND i.cycle = $3
           AND s.id = i.status AND s.grp <> 'done'
         RETURNING i.number",
    )
    .bind(organisation_id)
    .bind(project)
    .bind(from)
    .bind(to)
    .fetch_all(connection)
    .await
}

/// What is not done and is of this person or of nobody.
pub(super) async fn candidates(
    connection: &mut PgConnection,
    actor: &Actor,
    person: &str,
    project: Option<&str>,
    workspace_id: Option<&str>,
) -> Result<Vec<Candidate>, sqlx::Error> {
    sqlx::query_as(
        r#"SELECT i.project || '-' || i.number AS key, s.grp AS "group", i.priority, i.assignee,
            coalesce(c.state = 'active', false) AS in_active_cycle, i.seq AS age
         FROM items i
         JOIN statuses s ON s.id = i.status
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         LEFT JOIN cycles c ON c.id = i.cycle
         WHERE i.organisation_id = $1 AND s.grp <> 'done'
           AND (i.assignee = $2 OR i.assignee IS NULL)
           AND ($3::text IS NULL OR i.project = $3)
           AND ($4::text IS NULL OR p.workspace_id = $4)
           AND ($5::text[] IS NULL OR p.workspace_id = ANY($5))"#,
    )
    .bind(&actor.organisation_id)
    .bind(person)
    .bind(project)
    .bind(workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// The keys of up to 5 open items of the project that share at least half of the words
/// of the title. Words are compared by their English stem, with the full text search that
/// is part of every Postgres.
pub(super) async fn with_a_title_like(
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
