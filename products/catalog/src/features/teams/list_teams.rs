//! Lists the teams: `GET /v1/teams`.

use axum::{Json, extract::State};
use polder_core::{
    auth::Actor,
    domain::{Key, Name},
    error::ApiError,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;

#[derive(Serialize, sqlx::FromRow)]
struct Team {
    key: Key,
    name: Name,
    /// The keys of people who exist.
    members: Vec<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    actor.require("teams:read")?;
    let teams = select(&pool, &actor.organisation_id).await?;
    Ok(Json(json!({ "items": teams, "next_cursor": null })))
}

async fn select(pool: &PgPool, organisation_id: &str) -> Result<Vec<Team>, sqlx::Error> {
    sqlx::query_as("SELECT key, name, members FROM teams WHERE organisation_id = $1 ORDER BY key")
        .bind(organisation_id)
        .fetch_all(pool)
        .await
}
