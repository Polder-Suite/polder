//! The routes for schedules.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use chrono_tz::Tz;
use polder_core::{
    audit,
    auth::Actor,
    domain::Key,
    error::ApiError,
    http::{Body, Query, check_version, etag},
    people::check_people,
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{
    domain::{self, CheckedRotation},
    rotation::{Rotation, on_call, plan},
    store,
};
use crate::{
    people::{Person, check_members, not_members},
    policies,
};

#[derive(Deserialize)]
pub(super) struct InWorkspace {
    /// The key of a workspace.
    workspace: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Period {
    from: DateTime<Utc>,
    until: DateTime<Utc>,
}

/// A rotation and where it is.
#[derive(Serialize)]
struct Saved<R> {
    workspace: String,
    #[serde(flatten)]
    rotation: R,
    /// The people in it who are not a member of the workspace anymore.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_members: Vec<String>,
}

/// The fields of a `Rotation`, and the key of a workspace.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewSchedule {
    /// Left out keeps it where it is, or for a new one is the only workspace.
    workspace: Option<String>,
    name: String,
    /// In an answer, and ignored when sent.
    #[serde(default, rename = "not_members")]
    _not_members: Option<Value>,
    time_zone: Tz,
    starts_on: NaiveDate,
    handoff_time: NaiveTime,
    shift_days: u16,
    people: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewOverride {
    person: String,
    from: DateTime<Utc>,
    until: DateTime<Utc>,
}

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<InWorkspace>,
) -> Result<Json<Value>, ApiError> {
    actor.require("schedules:read")?;
    let mut connection = pool.acquire().await?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, &actor, asked).await?;
    let found = store::list(&mut connection, &actor, workspace.as_deref()).await?;
    let ids: Vec<String> = found.iter().map(|(id, _)| id.clone()).collect();
    let now = Utc::now();
    let schedules = store::load(&mut connection, &actor.organisation_id, &ids, now).await?;
    let items: Vec<Value> = found
        .iter()
        .filter_map(|(id, workspace)| {
            let (rotation, overrides) = schedules.get(id)?;
            Some(json!({
                "id": id,
                "workspace": workspace,
                "name": rotation.name,
                "time_zone": rotation.time_zone,
                "shift_days": rotation.shift_days,
                "people": rotation.people,
                "now": on_call(rotation, overrides, now),
            }))
        })
        .collect();
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

pub(super) async fn shifts(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Query(Period { from, until }): Query<Period>,
) -> Result<Json<Value>, ApiError> {
    actor.require("schedules:read")?;
    let period = domain::Period::of_shifts(from, until)?;
    let mut connection = pool.acquire().await?;
    let ids = std::slice::from_ref(&id);
    if !store::hidden(&mut connection, &actor, ids)
        .await?
        .is_empty()
    {
        return Err(unknown(&id));
    }
    let schedules =
        store::load(&mut connection, &actor.organisation_id, ids, period.from()).await?;
    let (rotation, overrides) = schedules.get(&id).ok_or_else(|| unknown(&id))?;
    let items = plan(rotation, overrides, period.from(), period.until());
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

pub(super) async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("schedules:read")?;
    let mut connection = pool.acquire().await?;
    let found = store::find(&mut connection, &actor, &id)
        .await?
        .ok_or_else(|| unknown(&id))?;
    let rotation = found.rotation.0;
    // Those of an override too, because they are paged just the same.
    let mut people = store::people_in_overrides(&mut connection, &actor, &id).await?;
    people.extend(rotation.people.iter().cloned());
    let saved = Saved {
        not_members: not_members(
            &mut connection,
            &actor.organisation_id,
            &found.workspace_id,
            &people,
        )
        .await?,
        workspace: found.workspace,
        rotation,
    };
    Ok((etag(found.version), Json(saved)))
}

pub(super) async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewSchedule>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("schedules:write")?;
    actor.refuse_agent()?;
    let id = Key::parse("schedule", &id)?;
    let rotation = CheckedRotation::parse(Rotation {
        name: new.name,
        time_zone: new.time_zone,
        starts_on: new.starts_on,
        handoff_time: new.handoff_time,
        shift_days: new.shift_days,
        people: new.people,
    })?;

    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    check_people(&mut transaction, organisation, rotation.people()).await?;
    store::lock_rota(&mut transaction, &actor).await?;
    let current = store::lock(&mut transaction, &actor, &id).await?;
    if let Some(current) = &current {
        // An id that something hidden has can only be said to be taken.
        if !actor.may_read(Some(&current.workspace_id)) {
            return Err(ApiError::conflict(
                "id_taken",
                format!("The schedule id {id} is taken"),
                "Choose another id",
            ));
        }
        actor.require_change(Some(&current.workspace_id))?;
    }
    check_version(&headers, current.as_ref().map(|current| current.version))?;
    let asked = new.workspace.as_deref();
    let moved = match (&current, asked) {
        (None, _) => Some(workspaces::for_new(&mut transaction, &actor, asked).await?),
        (Some(_), None) => None,
        (Some(current), Some(asked)) => {
            let at = &current.workspace_id;
            let moved = workspaces::move_to(&mut transaction, &actor, at, asked).await?;
            if moved.is_some() {
                check_unused(&mut transaction, &actor, &id).await?;
            }
            moved
        }
    };
    // Who is in it already may stay, unless it moves.
    let (workspace_id, workspace, there) = match (moved, current) {
        (None, Some(current)) => (
            current.workspace_id,
            current.workspace,
            current.rotation.0.people,
        ),
        (Some(moved), _) => (moved.id, moved.key, Vec::new()),
        (None, None) => return Err(ApiError::internal("a new schedule without a workspace")),
    };
    let changeable = actor.changeable_workspace(Some(&workspace_id))?;
    check_members(
        &mut transaction,
        organisation,
        &workspace_id,
        rotation.people(),
        &there,
    )
    .await?;
    let not_members = not_members(
        &mut transaction,
        organisation,
        &workspace_id,
        rotation.people(),
    )
    .await?;
    let version = store::save(&mut transaction, &actor, &changeable, &id, &rotation).await?;
    let saved = Saved {
        workspace,
        rotation,
        not_members,
    };
    audit::record(
        &mut transaction,
        &actor,
        "schedule.saved",
        id.as_str(),
        json!(saved),
    )
    .await?;
    transaction.commit().await?;
    Ok((etag(version), Json(saved)))
}

pub(super) async fn add_override(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Body(new): Body<NewOverride>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("schedules:write")?;
    actor.refuse_agent()?;
    let period = domain::Period::of_override(new.from, new.until)?;
    let mut transaction = pool.begin().await?;
    let schedule = store::changeable(&mut transaction, &actor, &id)
        .await?
        .ok_or_else(|| unknown(&id))?;
    let person = Person::find(&mut transaction, &actor, &new.person).await?;
    check_members(
        &mut transaction,
        &actor.organisation_id,
        schedule.workspace_id(),
        std::slice::from_ref(&new.person),
        &[],
    )
    .await?;
    let override_id =
        store::add_override(&mut transaction, &actor, &schedule, &person, period).await?;
    audit::record(
        &mut transaction,
        &actor,
        "override.added",
        &id,
        json!({ "id": override_id, "override": new }),
    )
    .await?;
    transaction.commit().await?;
    let body = json!({
        "id": override_id, "person": new.person, "from": new.from, "until": new.until,
    });
    Ok((StatusCode::CREATED, Json(body)))
}

pub(super) async fn remove_override(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((id, override_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    actor.require("schedules:write")?;
    actor.refuse_agent()?;
    let mut transaction = pool.begin().await?;
    let no_override = || {
        ApiError::not_found(
            format!("The schedule {id} has no override {override_id}"),
            "Find the id with GET /v1/schedules/{id}/shifts",
        )
    };
    let schedule = store::changeable(&mut transaction, &actor, &id)
        .await?
        .ok_or_else(no_override)?;
    let (person, from, until) =
        store::remove_override(&mut transaction, &actor, &schedule, &override_id)
            .await?
            .ok_or_else(no_override)?;
    let removed = NewOverride {
        person,
        from,
        until,
    };
    audit::record(
        &mut transaction,
        &actor,
        "override.removed",
        &id,
        json!({ "id": override_id, "override": removed }),
    )
    .await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Moving a schedule that a policy pages would change who is paged without saying so.
async fn check_unused(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &Key,
) -> Result<(), ApiError> {
    let used = policies::using_schedule(connection, actor, id).await?;
    if used.is_empty() {
        return Ok(());
    }
    let named: Vec<&str> = used
        .iter()
        .filter(|(_, at)| actor.may_read(Some(at)))
        .map(|(policy, _)| policy.as_str())
        .collect();
    let title = if named.is_empty() {
        "A policy pages this schedule".to_owned()
    } else {
        format!("The schedule is used by the policies {}", named.join(", "))
    };
    Err(ApiError::conflict(
        "in_use_here",
        title,
        "Take it out of those policies first, or make a new schedule there",
    ))
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no schedule {id}"),
        "Create it with PUT /v1/schedules/{id}",
    )
}
