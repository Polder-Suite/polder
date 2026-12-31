//! Projects, their statuses and the board.

use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query, check_version, etag},
    id, workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{Page, items, lock_organisation, page, required};
use crate::status::{self, Existing, Group, Refusal, Wanted};

#[derive(Serialize, sqlx::FromRow)]
pub struct Status {
    pub id: String,
    pub name: String,
    pub group: String,
}

#[derive(Serialize)]
pub struct Project {
    pub key: String,
    pub name: String,
    /// The key of its workspace.
    pub workspace: String,
    pub statuses: Vec<Status>,
    pub version: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewProject {
    name: String,
    /// The key of a workspace. Left out keeps it, and a new project goes in the only one.
    workspace: Option<String>,
    /// Left out keeps what there is. A new project then gets the defaults.
    statuses: Option<Vec<Wanted>>,
}

pub fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no project {key}"),
        "Find it with GET /v1/projects, or create it with PUT /v1/projects/{key}",
    )
}

#[derive(Deserialize)]
pub struct ProjectQuery {
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

/// The id of the workspace of a project that the actor can see.
pub(crate) async fn workspace_of(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT workspace_id FROM projects WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await
}

/// Refuses a project that the actor cannot see or change, or whose workspace takes
/// nothing new.
pub(crate) async fn check_open(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<(), ApiError> {
    let workspace = workspace_of(connection, actor, key)
        .await?
        .ok_or_else(|| unknown(key))?;
    actor.require_change(Some(&workspace))?;
    workspaces::check_open_id(connection, &actor.organisation_id, &workspace).await
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<Page<Project>>, ApiError> {
    actor.require("projects:read")?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let mut connection = pool.acquire().await?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, &actor, asked).await?;
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT key FROM projects WHERE organisation_id = $1 AND ($2::text IS NULL OR key > $2)
           AND ($4::text IS NULL OR workspace_id = $4)
           AND ($5::text[] IS NULL OR workspace_id = ANY($5))
         ORDER BY key LIMIT $3",
    )
    .bind(&actor.organisation_id)
    .bind(query.cursor)
    .bind(limit + 1)
    .bind(workspace)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    let keys = page(keys, limit, Clone::clone);
    let mut items = Vec::new();
    for key in keys.items {
        items.push(read(&mut connection, &actor, &key).await?);
    }
    Ok(Json(Page {
        items: items.into_iter().flatten().collect(),
        next_cursor: keys.next_cursor,
    }))
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("projects:read")?;
    let mut connection = pool.acquire().await?;
    let project = read(&mut connection, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    Ok((etag(project.version), Json(project)))
}

/// The project, when there is one that the actor can see.
pub async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<Project>, sqlx::Error> {
    let organisation_id = &actor.organisation_id;
    let found: Option<(String, i32, String)> = sqlx::query_as(
        "SELECT p.name, p.version, w.key FROM projects p
         JOIN workspaces w ON w.id = p.workspace_id
         WHERE p.organisation_id = $1 AND p.key = $2
           AND ($3::text[] IS NULL OR p.workspace_id = ANY($3))",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(&mut *connection)
    .await?;
    let Some((name, version, workspace)) = found else {
        return Ok(None);
    };
    let statuses = sqlx::query_as(
        r#"SELECT id, name, grp AS "group" FROM statuses
           WHERE organisation_id = $1 AND project = $2 ORDER BY position"#,
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await?;
    Ok(Some(Project {
        key: key.to_owned(),
        name,
        workspace,
        statuses,
        version,
    }))
}

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewProject>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("projects:write")?;
    actor.refuse_agent()?;
    actor.person()?;
    if !status::is_project_key(&key) {
        return Err(ApiError::invalid(
            format!("{key:?} is not a valid key for a project"),
            "Use 2 to 10 capitals and digits, starting with a letter, for example PAY",
        ));
    }
    let name = required("name", &new.name, 100)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let current: Option<String> = sqlx::query_scalar(
        "SELECT workspace_id FROM projects WHERE organisation_id = $1 AND key = $2",
    )
    .bind(&actor.organisation_id)
    .bind(&key)
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some(at) = &current {
        // A key that something hidden has can only be said to be taken.
        if !actor.may_read(Some(at)) {
            return Err(ApiError::conflict(
                "key_taken",
                format!("The key {key} is taken"),
                "Choose another key",
            ));
        }
        actor.require_change(Some(at))?;
    }
    let before = read(&mut transaction, &actor, &key).await?;
    check_version(&headers, before.as_ref().map(|project| project.version))?;
    let in_use: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT status FROM items WHERE organisation_id = $1 AND project = $2",
    )
    .bind(&actor.organisation_id)
    .bind(&key)
    .fetch_all(&mut *transaction)
    .await?;
    let existing: Vec<Existing> = before
        .iter()
        .flat_map(|project| &project.statuses)
        .map(|status| Existing {
            id: status.id.clone(),
            name: status.name.clone(),
            has_items: in_use.contains(&status.id),
        })
        .collect();
    let wanted = match new.statuses {
        Some(wanted) => wanted,
        None => match &before {
            Some(project) => project
                .statuses
                .iter()
                .map(|status| {
                    Ok(Wanted {
                        id: Some(status.id.clone()),
                        name: status.name.clone(),
                        group: group(&status.group)?,
                    })
                })
                .collect::<Result<_, ApiError>>()?,
            None => status::DEFAULTS
                .map(|(name, group)| Wanted {
                    id: None,
                    name: name.to_owned(),
                    group,
                })
                .into(),
        },
    };
    let plan = status::plan(&existing, &wanted).map_err(|refusal| refused(&key, refusal))?;
    let asked = new.workspace.as_deref();
    let workspace = match current {
        None => {
            workspaces::for_new(&mut transaction, &actor, asked)
                .await?
                .id
        }
        Some(current) => match asked {
            Some(asked) => workspaces::move_to(&mut transaction, &actor, &current, asked)
                .await?
                .map_or(current, |moved| moved.id),
            None => current,
        },
    };
    sqlx::query(
        "INSERT INTO projects AS p (organisation_id, key, name, workspace_id)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (organisation_id, key) DO UPDATE
         SET name = excluded.name, workspace_id = excluded.workspace_id,
             version = p.version + 1",
    )
    .bind(&actor.organisation_id)
    .bind(&key)
    .bind(&name)
    .bind(&workspace)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "DELETE FROM statuses WHERE organisation_id = $1 AND project = $2 AND id = ANY($3)",
    )
    .bind(&actor.organisation_id)
    .bind(&key)
    .bind(&plan.removed)
    .execute(&mut *transaction)
    .await?;
    for (position, status) in plan.statuses.iter().enumerate() {
        sqlx::query(
            "INSERT INTO statuses (id, organisation_id, project, name, grp, position)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (id) DO UPDATE
             SET name = excluded.name, grp = excluded.grp, position = excluded.position",
        )
        .bind(status.id.clone().unwrap_or_else(|| id::new("sts")))
        .bind(&actor.organisation_id)
        .bind(&key)
        .bind(&status.name)
        .bind(status.group.as_str())
        .bind(position as i32)
        .execute(&mut *transaction)
        .await?;
    }
    let project = read(&mut transaction, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    audit::record(
        &mut transaction,
        &actor,
        "project.saved",
        &key,
        json!({
            "name": project.name,
            "workspace": project.workspace,
            "statuses": project.statuses,
        }),
    )
    .await?;
    transaction.commit().await?;
    Ok((etag(project.version), Json(project)))
}

fn group(name: &str) -> Result<Group, ApiError> {
    Group::ALL
        .into_iter()
        .find(|group| group.as_str() == name)
        .ok_or_else(|| ApiError::internal("a status has an unknown group"))
}

fn refused(key: &str, refusal: Refusal) -> ApiError {
    match refusal {
        Refusal::TooMany => ApiError::invalid(
            "There are too many statuses",
            format!("Use at most {} statuses", status::MAX_STATUSES),
        ),
        Refusal::BadName(name) => ApiError::invalid(
            format!("{name:?} is not a valid name for a status"),
            "Use 1 to 50 characters",
        ),
        Refusal::DoubleName(name) => ApiError::invalid(
            format!("Two statuses are named {name}"),
            "Give every status its own name. Capitals do not count.",
        ),
        Refusal::UnknownId(id) => ApiError::invalid(
            format!("{key} has no status with the id {id}"),
            format!("Read the ids with GET /v1/projects/{key}, or leave id out for a new status"),
        ),
        Refusal::DoubleId(id) => ApiError::invalid(
            format!("The status {id} is in the list twice"),
            "Send every status once",
        ),
        Refusal::NoStatusIn(group) => ApiError::invalid(
            format!("No status is in the group {}", group.as_str()),
            "Keep at least one status in each of todo, doing and done",
        ),
        Refusal::InUse(names) => ApiError::conflict(
            "status_in_use",
            format!("These statuses still have items: {}", names.join(", ")),
            format!(
                "Find them with GET /v1/items?project={key}&status={{id}}, move them with \
                 POST /v1/items/{{key}}/move, and save again. To rename a status, send its id."
            ),
        ),
    }
}

#[derive(Deserialize, Default)]
pub struct BoardQuery {
    /// The id of a cycle, or `none` for the backlog.
    pub cycle: Option<String>,
    /// The most items per column.
    pub limit: Option<i64>,
    /// The columns of a project in another workspace are empty.
    pub workspace: Option<String>,
}

pub async fn board(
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
    let project = read(&mut transaction, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut transaction, &actor, asked).await?;
    // A project is in one workspace, so this shows all of its cards or none.
    let is_elsewhere = workspace.is_some() && asked != Some(project.workspace.as_str());
    let mut columns = Vec::new();
    for status in &project.statuses {
        let (cards, total) = items::column(
            &mut transaction,
            &actor.organisation_id,
            &key,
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
            "more": total > cards.len() as i64,
            "items": cards,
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
