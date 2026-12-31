use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::{DateTime, Datelike, TimeDelta, Utc};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query, check_key, check_version, etag},
    id,
    people::check_people,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, types::Json as Jsonb};

use crate::rotation::{Override, Rotation, on_call, plan};

pub async fn list(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.require("schedules:read")?;
    let mut connection = pool.acquire().await?;
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM schedules WHERE organisation_id = $1 ORDER BY id")
            .bind(&actor.organisation_id)
            .fetch_all(&mut *connection)
            .await?;
    let now = Utc::now();
    let schedules = load(&mut connection, &actor.organisation_id, &ids, now).await?;
    let items: Vec<Value> = ids
        .iter()
        .filter_map(|id| {
            let (rotation, overrides) = schedules.get(id)?;
            Some(json!({
                "id": id,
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
    let (rotation, version): (Jsonb<Rotation>, i32) = sqlx::query_as(
        "SELECT rotation, version FROM schedules WHERE organisation_id = $1 AND id = $2",
    )
    .bind(&actor.organisation_id)
    .bind(&id)
    .fetch_optional(&pool)
    .await?
    .ok_or_else(|| unknown(&id))?;
    Ok((etag(version), Json(rotation.0)))
}

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    headers: HeaderMap,
    Body(rotation): Body<Rotation>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("schedules:write")?;
    actor.refuse_agent()?;
    check_key("schedule", &id)?;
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
    let current: Option<i32> = sqlx::query_scalar(
        "SELECT version FROM schedules WHERE organisation_id = $1 AND id = $2 FOR UPDATE",
    )
    .bind(&actor.organisation_id)
    .bind(&id)
    .fetch_optional(&mut *transaction)
    .await?;
    check_version(&headers, current)?;
    let version: i32 = sqlx::query_scalar(
        "INSERT INTO schedules AS s (organisation_id, id, rotation) VALUES ($1, $2, $3)
         ON CONFLICT (organisation_id, id)
         DO UPDATE SET rotation = excluded.rotation, version = s.version + 1
         RETURNING version",
    )
    .bind(&actor.organisation_id)
    .bind(&id)
    .bind(Jsonb(&rotation))
    .fetch_one(&mut *transaction)
    .await?;
    audit::record(
        &mut transaction,
        &actor,
        "schedule.saved",
        &id,
        json!(rotation),
    )
    .await?;
    transaction.commit().await?;
    Ok((etag(version), Json(rotation)))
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
    let exists: Option<i32> =
        sqlx::query_scalar("SELECT 1 FROM schedules WHERE organisation_id = $1 AND id = $2")
            .bind(&actor.organisation_id)
            .bind(&schedule)
            .fetch_optional(&mut *transaction)
            .await?;
    exists.ok_or_else(|| unknown(&schedule))?;
    let people = std::slice::from_ref(&new.person);
    check_people(&mut transaction, &actor.organisation_id, people).await?;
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
    let (person, from, until): (String, DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
        "DELETE FROM overrides WHERE organisation_id = $1 AND schedule_id = $2 AND id = $3
         RETURNING person_key, starts_at, ends_at",
    )
    .bind(&actor.organisation_id)
    .bind(&schedule)
    .bind(&id)
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or_else(|| {
        ApiError::not_found(
            format!("The schedule {schedule} has no override {id}"),
            "Find the id with GET /v1/schedules/{id}/shifts",
        )
    })?;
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
