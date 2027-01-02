//! Deletes an item: `DELETE /v1/items/{key}`.

use crate::{
    domain::{
        history::{Differences, Event},
        item::{ItemKey, Title},
    },
    shared::begin_change,
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use chrono::Utc;
use polder_core::{
    access::ChangeableWorkspace, audit, auth::Actor, error::ApiError, http::check_version,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

/// For an item that was just read.
async fn delete(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    key: &ItemKey,
    title: &Title,
) -> Result<(), ApiError> {
    remove(connection, &actor.organisation_id, workspace, key).await?;
    let mut differences = Differences::default();
    differences.add("title", json!(title), Value::Null);
    remember(
        connection,
        actor,
        workspace,
        key,
        Event::Deleted,
        differences,
    )
    .await?;
    audit::record(
        connection,
        actor,
        "item.deleted",
        &key.to_string(),
        json!({}),
    )
    .await?;
    Ok(())
}

async fn remove(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    key: &ItemKey,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM items WHERE organisation_id = $1 AND project = $2 AND number = $3")
        .bind(organisation_id)
        .bind(&key.project)
        .bind(key.number)
        .execute(connection)
        .await?;
    Ok(())
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    changer(&actor)?;
    let mut transaction = begin_change(&pool, &actor).await?;
    let item = ItemKey::parse(&key).ok_or_else(|| unknown(&key))?;
    let (title, version, workspace_id) = read(&mut transaction, &actor, &item, &key).await?;
    let workspace = actor.changeable_workspace(Some(&workspace_id))?;
    check_version(&headers, Some(version))?;
    delete(&mut transaction, &actor, &workspace, &item, &title).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The title, version and workspace of an item that the actor can see.
async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    item: &ItemKey,
    key: &str,
) -> Result<(Title, i32, String), ApiError> {
    let found = sqlx::query_as(
        "SELECT i.title, i.version, p.workspace_id FROM items i
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         WHERE i.organisation_id = $1 AND i.project = $2 AND i.number = $3
           AND ($4::text[] IS NULL OR p.workspace_id = ANY($4))",
    )
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    found.ok_or_else(|| unknown(key))
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items?q={text}",
    )
}

/// Who may change what exists: a person, or an agent acting for one.
fn changer(actor: &Actor) -> Result<(), ApiError> {
    actor.require("items:write")?;
    actor.person()?;
    Ok(())
}

/// Part of the change that it is about, in the same transaction.
async fn remember(
    connection: &mut PgConnection,
    actor: &Actor,
    _workspace: &ChangeableWorkspace,
    item: &ItemKey,
    event: Event,
    differences: Differences,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO item_history
            (organisation_id, project, number, at, person_key, actor, kind, changes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(Utc::now())
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(event.as_str())
    .bind(differences.into_value())
    .execute(connection)
    .await?;
    Ok(())
}
