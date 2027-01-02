//! Deletes a collection without pages: `DELETE /v1/collections/{id}`.

use crate::domain::collection::CollectionName;
use crate::shared::lock_organisation;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use polder_core::access::ChangeableWorkspace;
use polder_core::audit;
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use serde_json::json;
use sqlx::{PgConnection, PgPool};

#[derive(sqlx::FromRow)]
struct Collection {
    id: String,
    workspace_id: String,
    name: CollectionName,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    arranger(&actor)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let collection = in_path(&mut transaction, &actor, &id).await?;
    let workspace = actor.changeable_workspace(Some(&collection.workspace_id))?;
    delete(&mut transaction, &actor, &workspace, &collection).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A person or their agent arranges the collections.
fn arranger(actor: &Actor) -> Result<(), ApiError> {
    actor.require("pages:write")?;
    actor.person()?;
    Ok(())
}

/// Only an empty one, so that no page goes with it. The workspace is the proof that it
/// may be changed.
async fn delete(
    connection: &mut PgConnection,
    actor: &Actor,
    _: &ChangeableWorkspace,
    collection: &Collection,
) -> Result<(), ApiError> {
    let id = &collection.id;
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages
         WHERE organisation_id = $1 AND collection_id = $2)",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .fetch_one(&mut *connection)
    .await?;
    if used {
        return Err(ApiError::conflict(
            "collection_has_pages",
            "There are pages in this collection",
            "Move them to another collection first. Archived pages count too.",
        ));
    }
    sqlx::query("DELETE FROM collections WHERE organisation_id = $1 AND id = $2")
        .bind(&actor.organisation_id)
        .bind(id)
        .execute(&mut *connection)
        .await?;
    let details = json!({ "name": collection.name });
    audit::record(connection, actor, "collection.deleted", id, details).await?;
    Ok(())
}

/// The collection in a path, if the actor may see it.
async fn in_path(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Collection, ApiError> {
    let found: Option<Collection> = sqlx::query_as(
        "SELECT c.id, c.workspace_id, c.name
         FROM collections c
         JOIN workspaces w ON w.id = c.workspace_id
         WHERE c.organisation_id = $1 AND c.id = $2
           AND ($3::text[] IS NULL OR c.workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    found.ok_or_else(|| {
        ApiError::not_found(
            format!("There is no collection {id}"),
            "Look up the ids with GET /v1/collections",
        )
    })
}
