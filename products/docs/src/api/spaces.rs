//! Spaces, and how their pages are organized.

use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query, check_key, check_version, etag},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{List, ListQuery, cut, limited, lock_organisation, nullable, required};
use crate::tree;

#[derive(Serialize, sqlx::FromRow)]
pub struct Space {
    pub key: String,
    pub name: String,
    pub description: Option<String>,
    pub agents_edit_directly: bool,
    pub version: i32,
}

/// What is left out stays as it is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSpace {
    name: String,
    #[serde(default, deserialize_with = "nullable")]
    description: Option<Option<String>>,
    agents_edit_directly: Option<bool>,
}

pub fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no space {key}"),
        "Find it with GET /v1/spaces, or create it with PUT /v1/spaces/{key}",
    )
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<ListQuery>,
) -> Result<Json<List<Space>>, ApiError> {
    actor.require("spaces:read")?;
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let spaces: Vec<Space> = sqlx::query_as(
        "SELECT key, name, description, agents_edit_directly, version FROM spaces
         WHERE organisation_id = $1 AND ($2::text IS NULL OR key > $2)
         ORDER BY key LIMIT $3",
    )
    .bind(&actor.organisation_id)
    .bind(query.cursor)
    .bind(limit + 1)
    .fetch_all(&pool)
    .await?;
    Ok(Json(cut(spaces, limit, |space| space.key.clone())))
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("spaces:read")?;
    let mut connection = pool.acquire().await?;
    let space = read(&mut connection, &actor.organisation_id, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    Ok((etag(space.version), Json(space)))
}

pub(crate) async fn read(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Option<Space>, sqlx::Error> {
    sqlx::query_as(
        "SELECT key, name, description, agents_edit_directly, version FROM spaces
         WHERE organisation_id = $1 AND key = $2",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_optional(connection)
    .await
}

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewSpace>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("spaces:write")?;
    // This also decides what agents may do.
    actor.refuse_agent()?;
    actor.person()?;
    check_key("space", &key)?;
    let name = required("name", &new.name, 100)?;
    if let Some(Some(description)) = &new.description {
        limited("description", description, 1000)?;
    }
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let before = read(&mut transaction, &actor.organisation_id, &key).await?;
    check_version(&headers, before.as_ref().map(|space| space.version))?;
    let (old_description, old_direct) = before.map_or((None, false), |space| {
        (space.description, space.agents_edit_directly)
    });
    let description = new
        .description
        .unwrap_or(old_description)
        .filter(|text| !text.trim().is_empty());
    let space: Space = sqlx::query_as(
        "INSERT INTO spaces AS s (organisation_id, key, name, description, agents_edit_directly)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (organisation_id, key) DO UPDATE
         SET name = excluded.name, description = excluded.description,
             agents_edit_directly = excluded.agents_edit_directly, version = s.version + 1
         RETURNING key, name, description, agents_edit_directly, version",
    )
    .bind(&actor.organisation_id)
    .bind(&key)
    .bind(&name)
    .bind(&description)
    .bind(new.agents_edit_directly.unwrap_or(old_direct))
    .fetch_one(&mut *transaction)
    .await?;
    audit::record(
        &mut transaction,
        &actor,
        "space.saved",
        &key,
        json!({ "name": space.name, "agents_edit_directly": space.agents_edit_directly }),
    )
    .await?;
    transaction.commit().await?;
    Ok((etag(space.version), Json(space)))
}

#[derive(Serialize, sqlx::FromRow)]
struct TreePage {
    id: String,
    title: String,
    kind: String,
    link: String,
    #[serde(skip)]
    parent: Option<String>,
}

/// The whole space at once, without archived pages.
pub async fn tree(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Value>, ApiError> {
    actor.require("spaces:read")?;
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    read(&mut connection, &actor.organisation_id, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    let pages: Vec<TreePage> = sqlx::query_as(
        "SELECT id, title, kind, '/pages/' || id AS link, parent FROM pages
         WHERE organisation_id = $1 AND space = $2 AND archived_at IS NULL
         ORDER BY position, id",
    )
    .bind(&actor.organisation_id)
    .bind(&key)
    .fetch_all(&mut *connection)
    .await?;
    let pages = pages
        .into_iter()
        .map(|page| (page.id.clone(), page.parent.clone(), page))
        .collect();
    Ok(Json(json!({ "space": key, "items": tree::nest(pages) })))
}
