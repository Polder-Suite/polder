use axum::{
    Json,
    extract::{Path, State},
};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, check_key},
    id,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

#[derive(Serialize, sqlx::FromRow)]
pub struct Person {
    id: String,
    key: String,
    name: String,
    email: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NewPerson {
    name: String,
    email: Option<String>,
}

pub async fn list(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.require("people:read")?;
    let people: Vec<Person> = sqlx::query_as(
        "SELECT id, key, name, email FROM people WHERE workspace_id = $1 ORDER BY key",
    )
    .bind(&actor.workspace_id)
    .fetch_all(&pool)
    .await?;
    Ok(Json(json!({ "items": people, "next_cursor": null })))
}

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewPerson>,
) -> Result<Json<Person>, ApiError> {
    actor.require("people:write")?;
    actor.refuse_agent()?;
    check_key("person", &key)?;
    if new.name.trim().is_empty() {
        return Err(ApiError::invalid("The name is empty", "Send a name"));
    }
    let mut transaction = pool.begin().await?;
    let person: Person = sqlx::query_as(
        "INSERT INTO people (id, workspace_id, key, name, email) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (workspace_id, key)
         DO UPDATE SET name = excluded.name, email = excluded.email
         RETURNING id, key, name, email",
    )
    .bind(id::new("per"))
    .bind(&actor.workspace_id)
    .bind(&key)
    .bind(new.name.trim())
    .bind(&new.email)
    .fetch_one(&mut *transaction)
    .await?;
    audit::record(&mut transaction, &actor, "person.saved", &key, json!(new)).await?;
    transaction.commit().await?;
    Ok(Json(person))
}
