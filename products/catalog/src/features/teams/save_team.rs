//! Adds or changes a team: `PUT /v1/teams/{key}`.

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
    http::{Body, check_version, etag},
    people::check_people,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

#[derive(Serialize)]
struct Team {
    key: Key,
    name: Name,
    /// The keys of people who exist.
    members: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewTeam {
    name: String,
    /// The keys of people.
    #[serde(default)]
    members: Vec<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewTeam>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("teams:write")?;
    // The team decides who gets paged.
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
