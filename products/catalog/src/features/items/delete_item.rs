//! Deletes an item: `DELETE /v1/items/{key}`. Only a retired item that no source sees.

use crate::{
    domain::item::{Kind, Lifecycle},
    shared::lock_organisation,
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use polder_core::{
    access::ChangeableWorkspace, audit, auth::Actor, domain::Key, error::ApiError,
    http::check_version,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    actor.require("services:write")?;
    let mut transaction = pool.begin().await?;
    let organisation = &actor.organisation_id;
    lock_organisation(&mut transaction, organisation).await?;
    let found = read(&mut transaction, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    let workspace = actor.changeable_workspace(Some(&found.workspace_id))?;
    check_version(&headers, Some(found.version))?;
    let item = found.item;
    if item.lifecycle != Lifecycle::Retired {
        return Err(ApiError::conflict(
            "not_retired",
            format!("{key} is not retired"),
            "Set its lifecycle to retired first with PUT /v1/items/{key}",
        ));
    }
    let seen_by = still_seen_by(&mut transaction, organisation, &key).await?;
    if !seen_by.is_empty() {
        return Err(ApiError::conflict(
            "still_seen",
            format!("{key} is still seen by {}", seen_by.join(", ")),
            "Remove it there and let the source sync again, or keep it retired",
        ));
    }
    delete(&mut transaction, organisation, &workspace, &item.key).await?;
    audit::record(&mut transaction, &actor, "item.deleted", &key, json!(item)).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What is deleted, as the audit log keeps it.
#[derive(Serialize, sqlx::FromRow)]
struct Item {
    key: Key,
    workspace: String,
    name: String,
    description: Option<String>,
    owner: Option<Key>,
    kind: Kind,
    properties: Value,
    lifecycle: Lifecycle,
    missing: bool,
}

#[derive(sqlx::FromRow)]
struct Found {
    #[sqlx(flatten)]
    item: Item,
    version: i32,
    workspace_id: String,
}

/// An item that the actor can see.
async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<Found>, sqlx::Error> {
    sqlx::query_as(
        "SELECT key, workspace, name, description, owner, kind, properties, lifecycle, missing,
                version, workspace_id
         FROM item_view WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await
}

/// The sources that still see this item, by name.
async fn still_seen_by(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT source FROM item_sources
         WHERE organisation_id = $1 AND item = $2 AND NOT missing ORDER BY source",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// Deletes an item of this workspace and everything about it.
async fn delete(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    key: &Key,
) -> Result<(), sqlx::Error> {
    for statement in [
        "DELETE FROM relations WHERE organisation_id = $1 AND (item = $2 OR target = $2)",
        "DELETE FROM item_sources WHERE organisation_id = $1 AND item = $2",
        "DELETE FROM changes WHERE organisation_id = $1 AND service = $2",
        "DELETE FROM items WHERE organisation_id = $1 AND key = $2",
    ] {
        sqlx::query(statement)
            .bind(organisation_id)
            .bind(key)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items, or create it with PUT /v1/items/{key}",
    )
}
