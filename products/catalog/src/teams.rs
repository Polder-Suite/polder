//! Teams, which own items. They are of the whole organisation and in no workspace.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
    routing::{get, put},
};
use polder_core::{
    audit,
    auth::Actor,
    domain::{Key, Name},
    error::ApiError,
    http::{Body, check_version, etag},
    people::check_people,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

pub fn routes() -> Router<PgPool> {
    Router::new()
        .route("/teams", get(list))
        .route("/teams/{key}", put(save))
}

#[derive(Serialize, sqlx::FromRow)]
struct Team {
    key: Key,
    name: Name,
    /// The keys of people who exist.
    members: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewTeam {
    name: String,
    /// The keys of people.
    #[serde(default)]
    members: Vec<String>,
}

async fn list(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.require("teams:read")?;
    let teams = select(&pool, &actor.organisation_id).await?;
    Ok(Json(json!({ "items": teams, "next_cursor": null })))
}

async fn save(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewTeam>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("teams:write")?;
    // The team decides who gets paged.
    actor.refuse_agent()?;
    let key = Key::parse("team", &key)?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    check_people(&mut transaction, organisation, &new.members).await?;
    let current = lock_version(&mut transaction, organisation, &key).await?;
    check_version(&headers, current)?;
    let team = Team {
        key,
        name: Name::parse("name", &new.name)?,
        members: new.members,
    };
    let version = upsert(&mut transaction, organisation, &team).await?;
    audit::record(
        &mut transaction,
        &actor,
        "team.saved",
        team.key.as_str(),
        json!(team),
    )
    .await?;
    transaction.commit().await?;
    Ok((etag(version), Json(team)))
}

async fn select(pool: &PgPool, organisation_id: &str) -> Result<Vec<Team>, sqlx::Error> {
    sqlx::query_as("SELECT key, name, members FROM teams WHERE organisation_id = $1 ORDER BY key")
        .bind(organisation_id)
        .fetch_all(pool)
        .await
}

/// `None` for a new team. Nobody else can change the team until the transaction ends.
async fn lock_version(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &Key,
) -> Result<Option<i32>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT version FROM teams WHERE organisation_id = $1 AND key = $2 FOR UPDATE",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_optional(connection)
    .await
}

/// Returns the new version. Ask [`check_people`] about the members first.
async fn upsert(
    connection: &mut PgConnection,
    organisation_id: &str,
    team: &Team,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO teams AS t (organisation_id, key, name, members) VALUES ($1, $2, $3, $4)
         ON CONFLICT (organisation_id, key) DO UPDATE
         SET name = excluded.name, members = excluded.members, version = t.version + 1
         RETURNING version",
    )
    .bind(organisation_id)
    .bind(&team.key)
    .bind(&team.name)
    .bind(&team.members)
    .fetch_one(connection)
    .await
}

/// Those of `keys` that are no team, sorted.
pub async fn unknown(
    connection: &mut PgConnection,
    organisation_id: &str,
    keys: &[&str],
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT asked FROM unnest($2::text[]) AS asked
         WHERE NOT EXISTS (SELECT 1 FROM teams WHERE organisation_id = $1 AND key = asked)
         ORDER BY asked",
    )
    .bind(organisation_id)
    .bind(keys)
    .fetch_all(connection)
    .await
}
