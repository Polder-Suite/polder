//! The routes for one item and for lists of them.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use polder_core::{
    auth::Actor,
    error::ApiError,
    http::{Body, Query, check_version, etag},
};
use sqlx::PgPool;

use super::{
    actions::{self, Changes, Filter, NewItem, changer},
    domain::Move,
    store::{Item, read},
};
use crate::shared::{Page, begin_change};

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Item>>, ApiError> {
    actions::find(&pool, &actor, filter).await.map(Json)
}

pub(super) async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("items:read")?;
    let mut connection = pool.acquire().await?;
    let item = Item::from(read(&mut connection, &actor, &key).await?);
    Ok((etag(item.version), Json(item)))
}

pub(super) async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(new): Body<NewItem>,
) -> Result<impl IntoResponse, ApiError> {
    let mut transaction = begin_change(&pool, &actor).await?;
    let saved = actions::create(&mut transaction, &actor, new).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, etag(saved.item.version), Json(saved)))
}

pub(super) async fn patch(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(changes): Body<Changes>,
) -> Result<impl IntoResponse, ApiError> {
    changer(&actor)?;
    let mut transaction = begin_change(&pool, &actor).await?;
    let current = read(&mut transaction, &actor, &key).await?;
    check_version(&headers, Some(current.version))?;
    let saved = actions::change(&mut transaction, &actor, &key, changes, None).await?;
    transaction.commit().await?;
    Ok((etag(saved.item.version), Json(saved)))
}

pub(super) async fn post_move(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(to): Body<Move>,
) -> Result<impl IntoResponse, ApiError> {
    changer(&actor)?;
    let mut transaction = begin_change(&pool, &actor).await?;
    let current = read(&mut transaction, &actor, &key).await?;
    check_version(&headers, Some(current.version))?;
    let item = actions::place(&mut transaction, &actor, &key, &to).await?;
    transaction.commit().await?;
    Ok((etag(item.version), Json(item)))
}

pub(super) async fn delete(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    changer(&actor)?;
    actor.refuse_agent()?;
    let mut transaction = begin_change(&pool, &actor).await?;
    let item = read(&mut transaction, &actor, &key).await?;
    let workspace = actor.changeable_workspace(Some(&item.workspace_id))?;
    check_version(&headers, Some(item.version))?;
    let title = &item.fields.title;
    actions::delete(&mut transaction, &actor, &workspace, &item.key(), title).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
