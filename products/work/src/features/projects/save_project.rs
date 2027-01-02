//! Makes a project or changes it: `PUT /v1/projects/{key}`.

use crate::{
    domain::project::{
        DEFAULTS, Existing, Group, MAX_STATUSES, Plan, ProjectKey, ProjectName, Refusal, StatusId,
        StatusName, Wanted, plan,
    },
    shared::begin_change,
};
use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use polder_core::id;
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, check_version, etag},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewProject {
    name: String,
    /// The key of a workspace. Left out keeps it, and a new project goes in the only one.
    workspace: Option<String>,
    /// Left out keeps what there is. A new project then gets the defaults.
    statuses: Option<Vec<Wanted>>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewProject>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("projects:write")?;
    actor.person()?;
    let key = ProjectKey::parse(&key)?;
    let name = ProjectName::parse("name", &new.name)?;
    let organisation = &actor.organisation_id;
    let mut transaction = begin_change(&pool, &actor).await?;
    let current = workspace_of_any(&mut transaction, organisation, &key).await?;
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
    let before = read(&mut transaction, &actor, key.as_str()).await?;
    check_version(&headers, before.as_ref().map(|project| project.version))?;
    let in_use = statuses_in_use(&mut transaction, organisation, &key).await?;
    let wanted = new.statuses.unwrap_or_else(|| unchanged(before.as_ref()));
    let existing: Vec<Existing> = before
        .into_iter()
        .flat_map(|project| project.statuses)
        .map(|status| Existing {
            has_items: in_use.contains(&status.id),
            id: status.id,
            name: status.name,
        })
        .collect();
    let plan = plan(&existing, &wanted).map_err(|refusal| refused(&key, refusal))?;
    let asked = new.workspace.as_deref();
    let workspace = match current {
        None => {
            workspaces::for_new(&mut transaction, &actor, asked)
                .await?
                .id
        }
        Some(current) => {
            workspaces::check_same(&mut transaction, &actor, &current, asked).await?;
            current
        }
    };
    let workspace = actor.changeable_workspace(Some(&workspace))?;
    save(
        &mut transaction,
        organisation,
        &workspace,
        &key,
        &name,
        &plan,
    )
    .await?;
    let project = read(&mut transaction, &actor, key.as_str())
        .await?
        .ok_or_else(|| unknown(key.as_str()))?;
    audit::record(
        &mut transaction,
        &actor,
        "project.saved",
        key.as_str(),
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

/// The statuses when none are sent: what there is, or the defaults for a new project.
fn unchanged(before: Option<&Project>) -> Vec<Wanted> {
    match before {
        Some(project) => project
            .statuses
            .iter()
            .map(|status| Wanted {
                id: Some(status.id.as_str().to_owned()),
                name: status.name.to_string(),
                group: status.group,
            })
            .collect(),
        None => DEFAULTS
            .map(|(name, group)| Wanted {
                id: None,
                name: name.to_owned(),
                group,
            })
            .into(),
    }
}

fn refused(key: &ProjectKey, refusal: Refusal) -> ApiError {
    match refusal {
        Refusal::TooMany => ApiError::invalid(
            "There are too many statuses",
            format!("Use at most {} statuses", MAX_STATUSES),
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

/// The id of the workspace of a project, also of one that the actor cannot see.
async fn workspace_of_any(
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

/// The statuses that have items.
async fn statuses_in_use(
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

/// Adds a project to this workspace, or changes it. One that exists stays where it is.
async fn save(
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
         SET name = excluded.name, version = p.version + 1",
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

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no project {key}"),
        "Find it with GET /v1/projects, or create it with PUT /v1/projects/{key}",
    )
}
