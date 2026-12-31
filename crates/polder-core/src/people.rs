//! The people in a workspace.

use crate::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, check_key},
    id,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, put as put_route},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/people", get(list))
        .route("/people/{key}", put_route(put))
}

#[derive(Serialize, sqlx::FromRow)]
struct Person {
    id: String,
    key: String,
    name: String,
    email: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
struct ListedPerson {
    #[serde(flatten)]
    #[sqlx(flatten)]
    person: Person,
    /// `active` has an account here, `invited` has an open invitation of Hub, or `none`.
    sign_in: String,
    /// Of an open invitation, or an open link for a new password.
    link_expires_at: Option<DateTime<Utc>>,
    /// Is known in Polder Hub. Someone with an account who is not still has to show once
    /// who they are there.
    linked: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct NewPerson {
    name: String,
    email: Option<String>,
}

async fn list(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.require("people:read")?;
    let people: Vec<ListedPerson> = sqlx::query_as(
        "SELECT p.id, p.key, p.name, p.email, l.expires_at AS link_expires_at,
            CASE WHEN a.person_id IS NOT NULL THEN 'active'
                 WHEN l.person_id IS NOT NULL THEN 'invited'
                 ELSE 'none' END AS sign_in,
            EXISTS (SELECT 1 FROM linked_people i JOIN hub_connection h ON h.hub_id = i.hub_id
                WHERE i.person_id = p.id) AS linked
         FROM people p
         LEFT JOIN local_accounts a ON a.person_id = p.id
         LEFT JOIN sign_in_links l ON l.person_id = p.id AND l.expires_at > now()
         WHERE p.workspace_id = $1 ORDER BY p.key",
    )
    .bind(&actor.workspace_id)
    .fetch_all(&pool)
    .await?;
    Ok(Json(json!({ "items": people, "next_cursor": null })))
}

async fn put(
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

/// Returns the id of the workspace, and makes it when it is new.
pub async fn ensure_workspace(
    connection: &mut PgConnection,
    name: &str,
) -> Result<String, sqlx::Error> {
    sqlx::query("INSERT INTO workspaces (id, name) VALUES ($1, $2) ON CONFLICT (name) DO NOTHING")
        .bind(id::new("wsp"))
        .bind(name)
        .execute(&mut *connection)
        .await?;
    sqlx::query_scalar("SELECT id FROM workspaces WHERE name = $1")
        .bind(name)
        .fetch_one(connection)
        .await
}

/// Someone new gets the key as a name.
pub async fn ensure_person(
    connection: &mut PgConnection,
    workspace_id: &str,
    key: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO people (id, workspace_id, key, name) VALUES ($1, $2, $3, $3)
         ON CONFLICT (workspace_id, key) DO NOTHING",
    )
    .bind(id::new("per"))
    .bind(workspace_id)
    .bind(key)
    .execute(connection)
    .await?;
    Ok(())
}

/// For someone new. A person with this key is someone else, so this adds a number until
/// the key is free. Returns the id and the key.
pub(crate) async fn add_with_free_key(
    connection: &mut PgConnection,
    workspace_id: &str,
    wanted: &str,
    name: &str,
) -> Result<(String, String), ApiError> {
    let person_id = id::new("per");
    for number in 1..10_000 {
        let key = match number {
            1 => wanted.to_owned(),
            _ => format!("{wanted}-{number}"),
        };
        let added = sqlx::query(
            "INSERT INTO people (id, workspace_id, key, name) VALUES ($1, $2, $3, $4)
             ON CONFLICT (workspace_id, key) DO NOTHING",
        )
        .bind(&person_id)
        .bind(workspace_id)
        .bind(&key)
        .bind(name)
        .execute(&mut *connection)
        .await?;
        if added.rows_affected() == 1 {
            return Ok((person_id, key));
        }
    }
    Err(ApiError::internal("no free key for a person"))
}

/// Every name must be a person in this workspace.
pub async fn check_people(
    connection: &mut PgConnection,
    workspace_id: &str,
    keys: &[String],
) -> Result<(), ApiError> {
    let missing: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT key FROM unnest($2::text[]) AS key
         WHERE NOT EXISTS
            (SELECT 1 FROM people WHERE people.workspace_id = $1 AND people.key = key.key)
         ORDER BY key",
    )
    .bind(workspace_id)
    .bind(keys)
    .fetch_all(connection)
    .await?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(ApiError::invalid(
        format!("Unknown people: {}", missing.join(", ")),
        "Add them first with PUT /v1/people/{key}",
    ))
}
