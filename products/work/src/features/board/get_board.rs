//! Reads the board of a project: `GET /v1/projects/{key}/board`.

use crate::{
    domain::project::ProjectName,
    domain::{
        cycle::CycleId,
        item::{ItemKey, Kind, PersonKey, Priority, Title},
        project::{Group, ProjectKey, StatusId, StatusName},
    },
};
use axum::{
    Json,
    extract::{Path, State},
};
use chrono::{DateTime, Utc};
use polder_core::{auth::Actor, domain::Key, error::ApiError, http::Query, workspaces};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

/// An item without its description.
macro_rules! select_cards {
    () => {
        "SELECT i.project, i.number, i.type, i.title, i.priority, i.assignee, i.services,
            i.cycle, s.name AS status, i.status AS status_id, s.grp AS status_group,
            i.created_by, i.created_actor, i.created_at, i.updated_at, i.version,
            w.key AS workspace
         FROM items i
         JOIN statuses s ON s.id = i.status
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         JOIN workspaces w ON w.id = p.workspace_id"
    };
}

#[derive(Deserialize, Default)]
pub(super) struct BoardQuery {
    /// The id of a cycle, or `none` for the backlog.
    cycle: Option<String>,
    /// The most items per column.
    limit: Option<i64>,
    /// The columns of a project in another workspace are empty.
    workspace: Option<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(query): Query<BoardQuery>,
) -> Result<Json<Value>, ApiError> {
    actor.require("items:read")?;
    actor.require("projects:read")?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    // One snapshot, so that a card being moved is in exactly one column.
    let mut transaction = pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    let project = read_project(&mut transaction, &actor, &key)
        .await?
        .ok_or_else(|| unknown_project(&key))?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut transaction, &actor, asked).await?;
    // A project is in one workspace, so this shows all of its cards or none.
    let is_elsewhere = workspace.is_some() && asked != Some(project.workspace.as_str());
    let mut columns = Vec::new();
    for status in &project.statuses {
        let (items, total) = column(
            &mut transaction,
            &actor.organisation_id,
            &project.key,
            &status.id,
            query.cycle.as_deref(),
            if is_elsewhere { 0 } else { limit },
        )
        .await?;
        let total = if is_elsewhere { 0 } else { total };
        columns.push(json!({
            "id": status.id,
            "name": status.name,
            "group": status.group,
            "total": total,
            "more": total > items.len() as i64,
            "items": items,
        }));
    }
    Ok(Json(json!({
        "project": {
            "key": project.key,
            "name": project.name,
            "workspace": project.workspace,
            "version": project.version,
        },
        "cycle": query.cycle,
        "columns": columns,
    })))
}

/// The first items of one column in order, and how many there are. `cycle` is the id of
/// one, or `none`.
async fn column(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
    status: &StatusId,
    cycle: Option<&str>,
    limit: i64,
) -> Result<(Vec<Card>, i64), sqlx::Error> {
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
        select_cards!(),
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
    Ok((rows.into_iter().map(Card::from).collect(), total))
}

#[derive(sqlx::FromRow)]
struct Row {
    project: ProjectKey,
    number: i32,
    #[sqlx(rename = "type")]
    kind: Kind,
    title: Title,
    priority: Priority,
    assignee: Option<PersonKey>,
    services: Vec<Key>,
    cycle: Option<CycleId>,
    status: StatusName,
    status_id: StatusId,
    status_group: Group,
    created_by: Option<String>,
    created_actor: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    version: i32,
    workspace: String,
}

#[derive(Serialize)]
struct Card {
    key: ItemKey,
    project: ProjectKey,
    /// The key of the workspace of its project.
    workspace: String,
    #[serde(rename = "type")]
    kind: Kind,
    title: Title,
    priority: Priority,
    assignee: Option<PersonKey>,
    services: Vec<Key>,
    cycle: Option<CycleId>,
    status: StatusName,
    status_id: StatusId,
    status_group: Group,
    created_by: Option<String>,
    created_actor: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    version: i32,
}

impl From<Row> for Card {
    fn from(row: Row) -> Self {
        Self {
            key: ItemKey {
                project: row.project.clone(),
                number: row.number,
            },
            project: row.project,
            workspace: row.workspace,
            kind: row.kind,
            title: row.title,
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

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Status {
    pub id: StatusId,
    pub name: StatusName,
    pub group: Group,
}

#[derive(Serialize)]
pub(super) struct Project {
    pub key: ProjectKey,
    pub name: ProjectName,
    /// The key of its workspace.
    pub workspace: String,
    pub statuses: Vec<Status>,
    pub version: i32,
}

/// The project, when there is one that the actor can see.
async fn read_project(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<Project>, sqlx::Error> {
    let organisation_id = &actor.organisation_id;
    let found: Option<(ProjectKey, ProjectName, i32, String)> = sqlx::query_as(
        "SELECT p.key, p.name, p.version, w.key FROM projects p
         JOIN workspaces w ON w.id = p.workspace_id
         WHERE p.organisation_id = $1 AND p.key = $2
           AND ($3::text[] IS NULL OR p.workspace_id = ANY($3))",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(&mut *connection)
    .await?;
    let Some((key, name, version, workspace)) = found else {
        return Ok(None);
    };
    let statuses = sqlx::query_as(
        r#"SELECT id, name, grp AS "group" FROM statuses
           WHERE organisation_id = $1 AND project = $2 ORDER BY position"#,
    )
    .bind(organisation_id)
    .bind(&key)
    .fetch_all(connection)
    .await?;
    Ok(Some(Project {
        key,
        name,
        workspace,
        statuses,
        version,
    }))
}

fn unknown_project(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no project {key}"),
        "Find it with GET /v1/projects, or create it with PUT /v1/projects/{key}",
    )
}
