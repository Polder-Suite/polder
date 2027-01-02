//! Gives a collection another name: `PATCH /v1/collections/{id}`.

use crate::domain::collection::{CollectionName, name_of};
use crate::shared::lock_organisation;
use axum::Json;
use axum::extract::{Path, State};
use polder_core::access::ChangeableWorkspace;
use polder_core::audit;
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use polder_core::http::Body;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Renamed {
    name: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Collection {
    id: String,
    #[serde(skip)]
    workspace_id: String,
    /// The key of its workspace.
    workspace: String,
    name: CollectionName,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Body(new): Body<Renamed>,
) -> Result<Json<Collection>, ApiError> {
    arranger(&actor)?;
    let name = name_of(&new.name)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let mut collection = in_path(&mut transaction, &actor, &id).await?;
    let workspace = actor.changeable_workspace(Some(&collection.workspace_id))?;
    check_free(&mut transaction, &actor, &workspace, Some(&id), &name).await?;
    if collection.name != name {
        rename(&mut transaction, &actor, &workspace, &collection, &name).await?;
        collection.name = name;
    }
    transaction.commit().await?;
    Ok(Json(collection))
}

/// A person or their agent arranges the collections.
fn arranger(actor: &Actor) -> Result<(), ApiError> {
    actor.require("pages:write")?;
    actor.person()?;
    Ok(())
}

/// The workspace is only asked for as the proof that it may be changed.
async fn rename(
    connection: &mut PgConnection,
    actor: &Actor,
    _: &ChangeableWorkspace,
    collection: &Collection,
    name: &CollectionName,
) -> Result<(), sqlx::Error> {
    let id = &collection.id;
    sqlx::query("UPDATE collections SET name = $3 WHERE organisation_id = $1 AND id = $2")
        .bind(&actor.organisation_id)
        .bind(id)
        .bind(name)
        .execute(&mut *connection)
        .await?;
    let details = json!({ "name": name, "was": collection.name });
    audit::record(connection, actor, "collection.changed", id, details).await
}

/// Refuses a name that another collection of the workspace has. `own` is the id of the
/// one that gets the name.
async fn check_free(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    own: Option<&str>,
    name: &CollectionName,
) -> Result<(), ApiError> {
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM collections
         WHERE organisation_id = $1 AND workspace_id = $2 AND lower(name) = lower($3)
           AND id IS DISTINCT FROM $4)",
    )
    .bind(&actor.organisation_id)
    .bind(workspace.id())
    .bind(name)
    .bind(own)
    .fetch_one(connection)
    .await?;
    if !taken {
        return Ok(());
    }
    Err(ApiError::conflict(
        "name_taken",
        format!(
            "This workspace has a collection {:?} already",
            name.as_str()
        ),
        "Choose another name",
    ))
}

/// The collection in a path, if the actor may see it.
async fn in_path(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Collection, ApiError> {
    let found: Option<Collection> = sqlx::query_as(
        "SELECT c.id, c.workspace_id, w.key AS workspace, c.name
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
