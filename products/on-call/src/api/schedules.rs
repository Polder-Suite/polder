use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeDelta, Utc};
use chrono_tz::Tz;
use polder_core::{
    access, audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query, check_key, check_version, etag},
    id,
    people::check_people,
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, types::Json as Jsonb};

use crate::rotation::{Override, Rotation, on_call, plan};

#[derive(Deserialize)]
pub struct InWorkspace {
    /// The key of a workspace.
    workspace: Option<String>,
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<InWorkspace>,
) -> Result<Json<Value>, ApiError> {
    actor.require("schedules:read")?;
    let mut connection = pool.acquire().await?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, &actor, asked).await?;
    let found: Vec<(String, String)> = sqlx::query_as(
        "SELECT s.id, w.key FROM schedules s JOIN workspaces w ON w.id = s.workspace_id
         WHERE s.organisation_id = $1 AND ($2::text IS NULL OR s.workspace_id = $2)
           AND ($3::text[] IS NULL OR s.workspace_id = ANY($3))
         ORDER BY s.id",
    )
    .bind(&actor.organisation_id)
    .bind(workspace)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    let ids: Vec<String> = found.iter().map(|(id, _)| id.clone()).collect();
    let now = Utc::now();
    let schedules = load(&mut connection, &actor.organisation_id, &ids, now).await?;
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

#[derive(Deserialize)]
pub struct Period {
    from: DateTime<Utc>,
    until: DateTime<Utc>,
}

pub async fn shifts(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Query(Period { from, until }): Query<Period>,
) -> Result<Json<Value>, ApiError> {
    actor.require("schedules:read")?;
    check_year(from.year())?;
    check_year(until.year())?;
    // In the autumn, 92 days on the calendar last an hour longer.
    if from >= until || until - from > TimeDelta::days(92) + TimeDelta::hours(1) {
        return Err(ApiError::invalid(
            "The period is not valid",
            "Send a value for until that is later than from, by at most 92 days",
        ));
    }
    let mut connection = pool.acquire().await?;
    let ids = std::slice::from_ref(&id);
    if !hidden(&mut connection, &actor, ids).await?.is_empty() {
        return Err(unknown(&id));
    }
    let schedules = load(&mut connection, &actor.organisation_id, ids, from).await?;
    let (rotation, overrides) = schedules.get(&id).ok_or_else(|| unknown(&id))?;
    let items = plan(rotation, overrides, from, until);
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("schedules:read")?;
    let mut connection = pool.acquire().await?;
    let (rotation, version, workspace, workspace_id): (Jsonb<Rotation>, i32, String, String) =
        sqlx::query_as(
            "SELECT s.rotation, s.version, w.key, w.id
         FROM schedules s JOIN workspaces w ON w.id = s.workspace_id
         WHERE s.organisation_id = $1 AND s.id = $2
           AND ($3::text[] IS NULL OR s.workspace_id = ANY($3))",
        )
        .bind(&actor.organisation_id)
        .bind(&id)
        .bind(actor.readable())
        .fetch_optional(&mut *connection)
        .await?
        .ok_or_else(|| unknown(&id))?;
    // Those of an override too, because they are paged just the same.
    let mut people: Vec<String> = sqlx::query_scalar(
        "SELECT person_key FROM overrides
         WHERE organisation_id = $1 AND schedule_id = $2 AND ends_at > now()",
    )
    .bind(&actor.organisation_id)
    .bind(&id)
    .fetch_all(&mut *connection)
    .await?;
    people.extend(rotation.people.iter().cloned());
    let saved = Saved {
        not_members: not_members(
            &mut connection,
            &actor.organisation_id,
            &workspace_id,
            &people,
        )
        .await?,
        workspace,
        rotation: rotation.0,
    };
    Ok((etag(version), Json(saved)))
}

/// A rotation and where it is.
#[derive(Serialize)]
struct Saved {
    workspace: String,
    #[serde(flatten)]
    rotation: Rotation,
    /// The people in it who are not a member of the workspace anymore.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_members: Vec<String>,
}

/// Which of these people cannot be given work in the workspace.
pub async fn not_members(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace_id: &str,
    people: &[String],
) -> Result<Vec<String>, sqlx::Error> {
    let Some(members) = access::members_of(connection, organisation_id, workspace_id).await? else {
        return Ok(Vec::new());
    };
    let mut found: Vec<String> = people
        .iter()
        .filter(|person| !members.contains(person))
        .cloned()
        .collect();
    found.sort();
    found.dedup();
    Ok(found)
}

/// Refuses to put someone in a workspace's rota or policy who is not a member of it.
/// `there` are those who are in it already.
pub async fn check_members(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace_id: &str,
    people: &[String],
    there: &[String],
) -> Result<(), ApiError> {
    let mut outside = not_members(connection, organisation_id, workspace_id, people).await?;
    outside.retain(|person| !there.contains(person));
    if outside.is_empty() {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::BAD_REQUEST,
        "not_in_workspace",
        format!("Not a member of this workspace: {}", outside.join(", ")),
        "Add them to the workspace in Polder Hub, or choose someone who is a member",
    ))
}

/// The fields of a `Rotation`, and the key of a workspace.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSchedule {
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

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewSchedule>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("schedules:write")?;
    actor.refuse_agent()?;
    check_key("schedule", &id)?;
    let asked = new.workspace;
    let rotation = Rotation {
        name: new.name,
        time_zone: new.time_zone,
        starts_on: new.starts_on,
        handoff_time: new.handoff_time,
        shift_days: new.shift_days,
        people: new.people,
    };
    if rotation.people.is_empty() || rotation.people.len() > 100 {
        return Err(ApiError::invalid(
            "A schedule needs 1 to 100 people",
            "Send their keys in people, in the order of their turns",
        ));
    }
    if !(1..=365).contains(&rotation.shift_days) {
        return Err(ApiError::invalid(
            "shift_days is not valid",
            "Use 1 to 365, for example 7 for a week",
        ));
    }
    check_year(rotation.starts_on.year())?;

    let mut transaction = pool.begin().await?;
    check_people(&mut transaction, &actor.organisation_id, &rotation.people).await?;
    // As for policies, so that no step can start to use a schedule that is moving.
    sqlx::query("SELECT 1 FROM organisations WHERE id = $1 FOR NO KEY UPDATE")
        .bind(&actor.organisation_id)
        .execute(&mut *transaction)
        .await?;
    let current: Option<(i32, String, String, Jsonb<Rotation>)> = sqlx::query_as(
        "SELECT s.version, w.id, w.key, s.rotation
         FROM schedules s JOIN workspaces w ON w.id = s.workspace_id
         WHERE s.organisation_id = $1 AND s.id = $2 FOR UPDATE OF s",
    )
    .bind(&actor.organisation_id)
    .bind(&id)
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some((_, at, ..)) = &current {
        // An id that something hidden has can only be said to be taken.
        if !actor.may_read(Some(at)) {
            return Err(ApiError::conflict(
                "id_taken",
                format!("The schedule id {id} is taken"),
                "Choose another id",
            ));
        }
        actor.require_change(Some(at))?;
    }
    check_version(&headers, current.as_ref().map(|(version, ..)| *version))?;
    let organisation = &actor.organisation_id;
    let asked = asked.as_deref();
    let before = current
        .as_ref()
        .map(|(_, at, _, rotation)| (at.clone(), rotation.people.clone()));
    let (workspace_id, workspace) = match current {
        None => {
            let new = workspaces::for_new(&mut transaction, &actor, asked).await?;
            (new.id, new.key)
        }
        Some((_, at, key, _)) => match asked {
            None => (at, key),
            Some(asked) => match workspaces::move_to(&mut transaction, &actor, &at, asked).await? {
                None => (at, key),
                Some(moved) => {
                    check_unused(&mut transaction, &actor, &id).await?;
                    (moved.id, moved.key)
                }
            },
        },
    };
    // Who is in it already may stay, unless it moves.
    let there = before
        .filter(|(at, _)| *at == workspace_id)
        .map_or_else(Vec::new, |(_, people)| people);
    check_members(
        &mut transaction,
        organisation,
        &workspace_id,
        &rotation.people,
        &there,
    )
    .await?;
    let not_members = not_members(
        &mut transaction,
        organisation,
        &workspace_id,
        &rotation.people,
    )
    .await?;
    let version: i32 = sqlx::query_scalar(
        "INSERT INTO schedules AS s (organisation_id, id, rotation, workspace_id)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (organisation_id, id)
         DO UPDATE SET rotation = excluded.rotation, workspace_id = excluded.workspace_id,
             version = s.version + 1
         RETURNING version",
    )
    .bind(organisation)
    .bind(&id)
    .bind(Jsonb(&rotation))
    .bind(&workspace_id)
    .fetch_one(&mut *transaction)
    .await?;
    let saved = Saved {
        workspace,
        rotation,
        not_members,
    };
    audit::record(
        &mut transaction,
        &actor,
        "schedule.saved",
        &id,
        json!(saved),
    )
    .await?;
    transaction.commit().await?;
    Ok((etag(version), Json(saved)))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewOverride {
    person: String,
    from: DateTime<Utc>,
    until: DateTime<Utc>,
}

pub async fn add_override(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(schedule): Path<String>,
    Body(new): Body<NewOverride>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("schedules:write")?;
    actor.refuse_agent()?;
    if new.from >= new.until {
        return Err(ApiError::invalid(
            "The override ends before it starts",
            "Send a value for until that is later than from",
        ));
    }
    check_year(new.from.year())?;
    check_year(new.until.year())?;
    let mut transaction = pool.begin().await?;
    let at = workspace_of(&mut transaction, &actor, &schedule)
        .await?
        .ok_or_else(|| unknown(&schedule))?;
    actor.require_change(Some(&at))?;
    let people = std::slice::from_ref(&new.person);
    check_people(&mut transaction, &actor.organisation_id, people).await?;
    check_members(&mut transaction, &actor.organisation_id, &at, people, &[]).await?;
    let id = id::new("ovr");
    sqlx::query(
        "INSERT INTO overrides (id, organisation_id, schedule_id, person_key, starts_at, ends_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(&id)
    .bind(&actor.organisation_id)
    .bind(&schedule)
    .bind(&new.person)
    .bind(new.from)
    .bind(new.until)
    .execute(&mut *transaction)
    .await?;
    audit::record(
        &mut transaction,
        &actor,
        "override.added",
        &schedule,
        json!({ "id": id, "override": new }),
    )
    .await?;
    transaction.commit().await?;
    let body = json!({
        "id": id, "person": new.person, "from": new.from, "until": new.until,
    });
    Ok((StatusCode::CREATED, Json(body)))
}

pub async fn remove_override(
    State(pool): State<PgPool>,
    actor: Actor,
    Path((schedule, id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    actor.require("schedules:write")?;
    actor.refuse_agent()?;
    let mut transaction = pool.begin().await?;
    let no_override = || {
        ApiError::not_found(
            format!("The schedule {schedule} has no override {id}"),
            "Find the id with GET /v1/schedules/{id}/shifts",
        )
    };
    let at = workspace_of(&mut transaction, &actor, &schedule)
        .await?
        .ok_or_else(no_override)?;
    actor.require_change(Some(&at))?;
    let (person, from, until): (String, DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
        "DELETE FROM overrides WHERE organisation_id = $1 AND schedule_id = $2 AND id = $3
         RETURNING person_key, starts_at, ends_at",
    )
    .bind(&actor.organisation_id)
    .bind(&schedule)
    .bind(&id)
    .fetch_optional(&mut *transaction)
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
        &schedule,
        json!({ "id": id, "override": removed }),
    )
    .await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The workspace of a schedule that the actor can see.
async fn workspace_of(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT workspace_id FROM schedules WHERE organisation_id = $1 AND id = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await
}

/// Moving a schedule that a policy pages would change who is paged without saying so.
async fn check_unused(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<(), ApiError> {
    let used: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.id, p.workspace_id FROM escalation_policies p
         WHERE p.organisation_id = $1 AND EXISTS
            (SELECT 1 FROM jsonb_array_elements(p.steps) AS step WHERE step ->> 'schedule' = $2)
         ORDER BY p.id",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .fetch_all(connection)
    .await?;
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

/// Which of these schedules exist and the actor cannot see.
pub async fn hidden(
    connection: &mut PgConnection,
    actor: &Actor,
    ids: &[String],
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM schedules WHERE organisation_id = $1 AND id = ANY($2)
           AND NOT ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(ids)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// Rotations with the overrides that end after `after`.
pub type Schedules = HashMap<String, (Rotation, Vec<Override>)>;

#[derive(sqlx::FromRow)]
struct OverrideRow {
    id: String,
    schedule_id: String,
    person_key: String,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
}

pub async fn load(
    connection: &mut PgConnection,
    organisation_id: &str,
    ids: &[String],
    after: DateTime<Utc>,
) -> Result<Schedules, sqlx::Error> {
    let rotations: Vec<(String, Jsonb<Rotation>)> = sqlx::query_as(
        "SELECT id, rotation FROM schedules WHERE organisation_id = $1 AND id = ANY($2)",
    )
    .bind(organisation_id)
    .bind(ids)
    .fetch_all(&mut *connection)
    .await?;
    let mut schedules: Schedules = rotations
        .into_iter()
        .map(|(id, rotation)| (id, (rotation.0, Vec::new())))
        .collect();
    let overrides: Vec<OverrideRow> = sqlx::query_as(
        "SELECT id, schedule_id, person_key, starts_at, ends_at FROM overrides
         WHERE organisation_id = $1 AND schedule_id = ANY($2) AND ends_at > $3 ORDER BY number",
    )
    .bind(organisation_id)
    .bind(ids)
    .bind(after)
    .fetch_all(connection)
    .await?;
    for row in overrides {
        if let Some((_, list)) = schedules.get_mut(&row.schedule_id) {
            list.push(Override {
                id: row.id,
                person: row.person_key,
                from: row.starts_at,
                until: row.ends_at,
            });
        }
    }
    Ok(schedules)
}

/// Dates far away only come from mistakes, and date math can fail on them.
pub fn check_year(year: i32) -> Result<(), ApiError> {
    if (2000..2200).contains(&year) {
        Ok(())
    } else {
        Err(ApiError::invalid(
            format!("The year {year} is not valid"),
            "Use a date between 2000 and 2200",
        ))
    }
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no schedule {id}"),
        "Create it with PUT /v1/schedules/{id}",
    )
}
