//! The routes for collections.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use polder_core::{
    auth::Actor,
    error::ApiError,
    http::{Body, Query},
    workspaces,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{
    domain::{Collection, name_of},
    store,
};
use crate::shared::lock_organisation;

/// A person who is not an agent arranges the collections.
fn arranger(actor: &Actor) -> Result<(), ApiError> {
    actor.require("pages:write")?;
    actor.refuse_agent()?;
    actor.person()?;
    Ok(())
}

#[derive(Deserialize, Default)]
pub(super) struct Of {
    /// The key of a workspace.
    workspace: Option<String>,
}

/// For the API and for the tool.
pub(super) async fn find_all(
    pool: &PgPool,
    actor: &Actor,
    of: Of,
) -> Result<Vec<Collection>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let asked = of.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    Ok(store::list(&mut connection, actor, workspace.as_deref()).await?)
}

pub(super) async fn get_all(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(of): Query<Of>,
) -> Result<Json<Value>, ApiError> {
    let items = find_all(&pool, &actor, of).await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewCollection {
    /// Left out is the only one.
    workspace: Option<String>,
    name: String,
}

pub(super) async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(new): Body<NewCollection>,
) -> Result<(StatusCode, Json<Collection>), ApiError> {
    arranger(&actor)?;
    let name = name_of(&new.name)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let asked = new.workspace.as_deref();
    let workspace = workspaces::for_new(&mut transaction, &actor, asked).await?;
    let workspace = actor.changeable_workspace(Some(&workspace.id))?;
    store::check_free(&mut transaction, &actor, &workspace, None, &name).await?;
    let id = store::insert(&mut transaction, &actor, &workspace, &name).await?;
    let made = store::in_path(&mut transaction, &actor, &id).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(made)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Renamed {
    name: String,
}

pub(super) async fn patch(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Body(new): Body<Renamed>,
) -> Result<Json<Collection>, ApiError> {
    arranger(&actor)?;
    let name = name_of(&new.name)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let mut collection = store::in_path(&mut transaction, &actor, &id).await?;
    let workspace = actor.changeable_workspace(Some(&collection.workspace_id))?;
    store::check_free(&mut transaction, &actor, &workspace, Some(&id), &name).await?;
    if collection.name != name {
        store::rename(&mut transaction, &actor, &workspace, &collection, &name).await?;
        collection.name = name;
    }
    transaction.commit().await?;
    Ok(Json(collection))
}

pub(super) async fn delete(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    arranger(&actor)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let collection = store::in_path(&mut transaction, &actor, &id).await?;
    let workspace = actor.changeable_workspace(Some(&collection.workspace_id))?;
    store::delete(&mut transaction, &actor, &workspace, &collection).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
