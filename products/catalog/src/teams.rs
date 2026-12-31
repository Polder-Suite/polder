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
    http::{Body, check_key, check_version, etag},
    people::check_people,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

#[derive(Serialize, sqlx::FromRow)]
pub struct Team {
    key: String,
    name: String,
    members: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewTeam {
    name: String,
    /// The keys of people.
    #[serde(default)]
    members: Vec<String>,
}

pub async fn list(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.require("teams:read")?;
    let teams: Vec<Team> = sqlx::query_as(
        "SELECT key, name, members FROM teams WHERE organisation_id = $1 ORDER BY key",
    )
    .bind(&actor.organisation_id)
    .fetch_all(&pool)
    .await?;
    Ok(Json(json!({ "items": teams, "next_cursor": null })))
}

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewTeam>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("teams:write")?;
    // The team decides who gets paged.
    actor.refuse_agent()?;
    check_key("team", &key)?;
    let mut transaction = pool.begin().await?;
    check_people(&mut transaction, &actor.organisation_id, &new.members).await?;
    let current: Option<i32> = sqlx::query_scalar(
        "SELECT version FROM teams WHERE organisation_id = $1 AND key = $2 FOR UPDATE",
    )
    .bind(&actor.organisation_id)
    .bind(&key)
    .fetch_optional(&mut *transaction)
    .await?;
    check_version(&headers, current)?;
    let version: i32 = sqlx::query_scalar(
        "INSERT INTO teams AS t (organisation_id, key, name, members) VALUES ($1, $2, $3, $4)
         ON CONFLICT (organisation_id, key) DO UPDATE
         SET name = excluded.name, members = excluded.members, version = t.version + 1
         RETURNING version",
    )
    .bind(&actor.organisation_id)
    .bind(&key)
    .bind(&new.name)
    .bind(&new.members)
    .fetch_one(&mut *transaction)
    .await?;
    let team = Team {
        key,
        name: new.name,
        members: new.members,
    };
    audit::record(
        &mut transaction,
        &actor,
        "team.saved",
        &team.key,
        json!(team),
    )
    .await?;
    transaction.commit().await?;
    Ok((etag(version), Json(team)))
}
