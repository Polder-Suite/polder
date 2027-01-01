//! The routes for projects.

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
    workspaces,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;

use super::{
    domain::{DEFAULTS, Existing, MAX_STATUSES, ProjectKey, ProjectName, Refusal, Wanted, plan},
    store::{self, Project},
    unknown,
};
use crate::shared::{Page, begin_change, limit, page};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewProject {
    name: String,
    /// The key of a workspace. Left out keeps it, and a new project goes in the only one.
    workspace: Option<String>,
    /// Left out keeps what there is. A new project then gets the defaults.
    statuses: Option<Vec<Wanted>>,
}

#[derive(Deserialize)]
pub(super) struct ProjectQuery {
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

pub(super) async fn list(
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
    let keys = store::keys(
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
        items.extend(store::read(&mut connection, &actor, &key).await?);
    }
    Ok(Json(Page {
        items,
        next_cursor: keys.next_cursor,
    }))
}

pub(super) async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("projects:read")?;
    let mut connection = pool.acquire().await?;
    let project = store::read(&mut connection, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    Ok((etag(project.version), Json(project)))
}

pub(super) async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewProject>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("projects:write")?;
    actor.refuse_agent()?;
    actor.person()?;
    let key = ProjectKey::parse(&key)?;
    let name = ProjectName::parse("name", &new.name)?;
    let organisation = &actor.organisation_id;
    let mut transaction = begin_change(&pool, &actor).await?;
    let current = store::workspace_of_any(&mut transaction, organisation, &key).await?;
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
    let before = store::read(&mut transaction, &actor, key.as_str()).await?;
    check_version(&headers, before.as_ref().map(|project| project.version))?;
    let in_use = store::statuses_in_use(&mut transaction, organisation, &key).await?;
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
        Some(current) => match asked {
            Some(asked) => workspaces::move_to(&mut transaction, &actor, &current, asked)
                .await?
                .map_or(current, |moved| moved.id),
            None => current,
        },
    };
    let workspace = actor.changeable_workspace(Some(&workspace))?;
    store::save(
        &mut transaction,
        organisation,
        &workspace,
        &key,
        &name,
        &plan,
    )
    .await?;
    let project = store::read(&mut transaction, &actor, key.as_str())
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
