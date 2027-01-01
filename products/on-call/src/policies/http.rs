//! The routes for escalation policies.

use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use polder_core::{
    audit,
    auth::Actor,
    domain::{Key, Name},
    error::ApiError,
    http::{Body, Query, check_version, etag},
    people::check_people,
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{
    domain::{self, Steps, people_in},
    escalation::Step,
    store,
};
use crate::{
    people::{check_members, not_members},
    schedules,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    /// The key of a workspace. Left out keeps it where it is, or for a new one is the
    /// only workspace.
    workspace: Option<String>,
    name: String,
    /// Events for these services use this policy.
    #[serde(default)]
    services: Vec<String>,
    /// Handles every service without a policy. Takes over from the previous default.
    #[serde(default)]
    default: bool,
    steps: Vec<Step>,
    /// In an answer, and ignored when sent.
    #[serde(default, rename = "not_members")]
    _not_members: Vec<String>,
}

/// A policy as it is in the database.
#[derive(Serialize)]
struct Saved<N, K, S> {
    workspace: String,
    name: N,
    services: Vec<K>,
    default: bool,
    steps: S,
    /// The people in the steps who are not a member of the workspace anymore.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_members: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct InWorkspace {
    /// The key of a workspace.
    workspace: Option<String>,
}

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<InWorkspace>,
) -> Result<Json<Value>, ApiError> {
    actor.require("policies:read")?;
    let mut connection = pool.acquire().await?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, &actor, asked).await?;
    let policies = store::list(&mut connection, &actor, workspace.as_deref()).await?;
    Ok(Json(json!({ "items": policies, "next_cursor": null })))
}

pub(super) async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("policies:read")?;
    let mut connection = pool.acquire().await?;
    let found = store::find(&mut connection, &actor, &id)
        .await?
        .ok_or_else(|| {
            ApiError::not_found(
                format!("There is no escalation policy {id}"),
                "Create it with PUT /v1/escalation-policies/{id}",
            )
        })?;
    let not_members = not_members(
        &mut connection,
        &actor.organisation_id,
        &found.workspace_id,
        &people_in(&found.steps.0),
    )
    .await?;
    let policy = Saved {
        workspace: found.workspace,
        name: found.name,
        services: found.services,
        default: found.is_default,
        steps: found.steps.0,
        not_members,
    };
    Ok((etag(found.version), Json(policy)))
}

pub(super) async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    headers: HeaderMap,
    Body(policy): Body<Policy>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("policies:write")?;
    actor.refuse_agent()?;
    let id = Key::parse("policy", &id)?;
    let services = domain::services(policy.services)?;
    let name = Name::parse("name", &policy.name)?;

    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    schedules::lock_rota(&mut transaction, &actor).await?;
    let current = store::current(&mut transaction, &actor, &id).await?;
    if let Some(current) = &current {
        // An id that something hidden has can only be said to be taken.
        if !actor.may_read(Some(&current.workspace_id)) {
            return Err(ApiError::conflict(
                "id_taken",
                format!("The policy id {id} is taken"),
                "Choose another id",
            ));
        }
        actor.require_change(Some(&current.workspace_id))?;
    }
    let steps = Steps::parse(policy.steps)?;
    check_version(&headers, current.as_ref().map(|current| current.version))?;
    let asked = policy.workspace.as_deref();
    // Who is in it already may stay.
    let (workspace_id, workspace, there) = match current {
        Some(current) => {
            let at = &current.workspace_id;
            workspaces::check_same(&mut transaction, &actor, at, asked).await?;
            (
                current.workspace_id,
                current.workspace,
                people_in(&current.steps.0),
            )
        }
        None => {
            let new = workspaces::for_new(&mut transaction, &actor, asked).await?;
            (new.id, new.key, Vec::new())
        }
    };
    let changeable = actor.changeable_workspace(Some(&workspace_id))?;
    let people = steps.people();
    check_people(&mut transaction, organisation, &people).await?;
    check_schedules(&mut transaction, &actor, &workspace_id, &steps).await?;
    check_members(
        &mut transaction,
        organisation,
        &workspace_id,
        &people,
        &there,
    )
    .await?;
    let not_members = not_members(&mut transaction, organisation, &workspace_id, &people).await?;
    if policy.default {
        store::end_other_default(&mut transaction, &actor, &changeable, &id).await?;
    }
    let version = store::save(
        &mut transaction,
        &actor,
        &changeable,
        &id,
        &name,
        &steps,
        policy.default,
    )
    .await?;
    let taken =
        store::handled_by_another(&mut transaction, &actor, &changeable, &id, &services).await?;
    if let Some((service, other)) = taken {
        return Err(ApiError::conflict(
            "service_has_policy",
            format!("The service {service} already uses the policy {other}"),
            format!("Remove it from {other} first"),
        ));
    }
    store::save_services(&mut transaction, &actor, &changeable, &id, &services).await?;
    let saved = Saved {
        workspace,
        name,
        services,
        default: policy.default,
        steps,
        not_members,
    };
    audit::record(
        &mut transaction,
        &actor,
        "policy.saved",
        id.as_str(),
        json!(saved),
    )
    .await?;
    transaction.commit().await?;
    Ok((etag(version), Json(saved)))
}

/// A step only uses a schedule of the same workspace. Another one is like none.
async fn check_schedules(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: &str,
    steps: &Steps,
) -> Result<(), ApiError> {
    let asked = steps.schedules();
    let known = schedules::in_workspace(connection, actor, workspace_id, &asked).await?;
    match asked.iter().find(|id| !known.contains(id)) {
        None => Ok(()),
        Some(id) => Err(ApiError::invalid(
            format!("There is no schedule {id}"),
            "Create it first with PUT /v1/schedules/{id}",
        )),
    }
}
