//! The routes for people.

use axum::{
    Json,
    extract::{Path, State},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{
    domain::Details,
    store::{self, Person},
};
use crate::{
    access, audit,
    auth::Actor,
    domain::Key,
    error::ApiError,
    http::{Body, Query},
    workspaces,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewPerson {
    name: String,
    email: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Filter {
    /// Only those who can be given work in this workspace.
    workspace: Option<String>,
}

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Value>, ApiError> {
    actor.require("people:read")?;
    let only = match filter.workspace.as_deref() {
        Some(key) => {
            let mut connection = pool.acquire().await?;
            let workspace = workspaces::find(&mut connection, &actor, key).await?;
            access::members_of(&mut connection, &actor.organisation_id, &workspace.id).await?
        }
        None => None,
    };
    let people = store::list(&pool, &actor.organisation_id, only.as_deref()).await?;
    Ok(Json(json!({ "items": people, "next_cursor": null })))
}

pub(super) async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewPerson>,
) -> Result<Json<Person>, ApiError> {
    actor.require("people:write")?;
    actor.refuse_agent()?;
    let key = Key::parse("person", &key)?;
    let details = Details::parse(&new.name, new.email.as_deref())?;
    let mut transaction = pool.begin().await?;
    let person = store::save(&mut transaction, &actor.organisation_id, &key, &details)
        .await?
        .ok_or_else(|| {
            ApiError::conflict(
                "person_deleted",
                "This person deleted their account",
                "Add someone else under another key",
            )
        })?;
    audit::record(
        &mut transaction,
        &actor,
        "person.saved",
        key.as_str(),
        json!(details),
    )
    .await?;
    transaction.commit().await?;
    Ok(Json(person))
}
