//! Lists projects: `GET /v1/projects`.

use crate::{
    domain::project::{Group, ProjectKey, ProjectName, StatusId, StatusName},
    shared::{Page, limit, page},
};
use axum::{Json, extract::State};
use polder_core::{auth::Actor, error::ApiError, http::Query, workspaces};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
pub(super) struct ProjectQuery {
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<ProjectQuery>,
) -> Result<Json<Page<Project>>, ApiError> {
    actor.require("projects:read")?;
    let limit = limit(query.limit);
    let mut connection = pool.acquire().await?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, &actor, asked).await?;
    let after = query.cursor.as_deref();
    let keys = keys(
        &mut connection,
        &actor,
        workspace.as_deref(),
        after,
        limit + 1,
    )
    .await?;
    let keys = page(keys, limit, Clone::clone);
    let mut items = Vec::new();
    for key in keys.items {
        items.extend(read(&mut connection, &actor, &key).await?);
    }
    Ok(Json(Page {
        items,
        next_cursor: keys.next_cursor,
    }))
}

/// The keys after `after`, by key.
async fn keys(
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
async fn read(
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
