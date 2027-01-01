//! The queries on projects and their statuses.

use polder_core::{access::ChangeableWorkspace, auth::Actor, error::ApiError, id, workspaces};
use serde::Serialize;
use sqlx::PgConnection;

use super::{
    domain::{Group, Plan, ProjectKey, ProjectName, StatusId, StatusName},
    unknown,
};

#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct Status {
    pub id: StatusId,
    pub name: StatusName,
    pub group: Group,
}

#[derive(Serialize)]
pub(crate) struct Project {
    pub key: ProjectKey,
    pub name: ProjectName,
    /// The key of its workspace.
    pub workspace: String,
    pub statuses: Vec<Status>,
    pub version: i32,
}

/// A project that the actor can see.
#[derive(sqlx::FromRow)]
pub(crate) struct Found {
    pub key: ProjectKey,
    pub workspace_id: String,
}

/// A project that the actor may add to.
pub(crate) struct Open {
    pub key: ProjectKey,
    pub workspace: ChangeableWorkspace,
}

/// Where a project is, when there is one that the actor can see.
pub(crate) async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<Found>, sqlx::Error> {
    sqlx::query_as(
        "SELECT key, workspace_id FROM projects WHERE organisation_id = $1 AND key = $2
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
pub(crate) async fn open(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Open, ApiError> {
    let found = find(connection, actor, key)
        .await?
        .ok_or_else(|| unknown(key))?;
    let workspace = actor.changeable_workspace(Some(&found.workspace_id))?;
    workspaces::check_open_id(connection, &actor.organisation_id, &found.workspace_id).await?;
    Ok(Open {
        key: found.key,
        workspace,
    })
}

/// The id of the workspace of a project, also of one that the actor cannot see.
pub(super) async fn workspace_of_any(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &ProjectKey,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT workspace_id FROM projects WHERE organisation_id = $1 AND key = $2")
        .bind(organisation_id)
        .bind(key)
        .fetch_optional(connection)
        .await
}

/// The keys after `after`, by key.
pub(super) async fn keys(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: Option<&str>,
    after: Option<&str>,
    count: i64,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT key FROM projects WHERE organisation_id = $1 AND ($2::text IS NULL OR key > $2)
           AND ($4::text IS NULL OR workspace_id = $4)
           AND ($5::text[] IS NULL OR workspace_id = ANY($5))
         ORDER BY key LIMIT $3",
    )
    .bind(&actor.organisation_id)
    .bind(after)
    .bind(count)
    .bind(workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// The project, when there is one that the actor can see.
pub(crate) async fn read(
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

/// The statuses that have items.
pub(super) async fn statuses_in_use(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &ProjectKey,
) -> Result<Vec<StatusId>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT status FROM items WHERE organisation_id = $1 AND project = $2",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// Adds or changes a project, which is in `workspace` from then on.
pub(super) async fn save(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace: &ChangeableWorkspace,
    key: &ProjectKey,
    name: &ProjectName,
    plan: &Plan,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO projects AS p (organisation_id, key, name, workspace_id)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (organisation_id, key) DO UPDATE
         SET name = excluded.name, workspace_id = excluded.workspace_id,
             version = p.version + 1",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(name)
    .bind(workspace.id())
    .execute(&mut *connection)
    .await?;
    sqlx::query(
        "DELETE FROM statuses WHERE organisation_id = $1 AND project = $2 AND id = ANY($3)",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(&plan.removed)
    .execute(&mut *connection)
    .await?;
    for (position, status) in plan.statuses.iter().enumerate() {
        let id = match &status.id {
            Some(id) => id.as_str().to_owned(),
            None => id::new("sts"),
        };
        sqlx::query(
            "INSERT INTO statuses (id, organisation_id, project, name, grp, position)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (id) DO UPDATE
             SET name = excluded.name, grp = excluded.grp, position = excluded.position",
        )
        .bind(id)
        .bind(organisation_id)
        .bind(key)
        .bind(&status.name)
        .bind(status.group)
        .bind(position as i32)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

/// A status, asked for by id or name.
pub(crate) async fn find_status(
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

/// The status of an item that is made without one.
pub(crate) async fn first_todo(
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
pub(crate) async fn next_number(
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
