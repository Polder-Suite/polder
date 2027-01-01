//! Collections: what the pages of a workspace are kept in. Who may see and change
//! one follows from its workspace.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::Utc;
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query},
    id,
    workspaces::{self, Workspace},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{lock_organisation, required};

const MAX_NAME: usize = 100;

/// The name of the collection that a workspace gets with its first page.
const FIRST: &str = "General";

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Collection {
    pub id: String,
    #[serde(skip)]
    pub(crate) workspace_id: String,
    /// The key of its workspace.
    pub workspace: String,
    pub name: String,
}

macro_rules! select_collections {
    () => {
        "SELECT c.id, c.workspace_id, w.key AS workspace, c.name
         FROM collections c
         JOIN workspaces w ON w.id = c.workspace_id
         WHERE c.organisation_id = $1"
    };
}

async fn lookup(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Option<Collection>, sqlx::Error> {
    let found: Option<Collection> =
        sqlx::query_as(concat!(select_collections!(), " AND c.id = $2"))
            .bind(&actor.organisation_id)
            .bind(id)
            .fetch_optional(connection)
            .await?;
    Ok(found.filter(|found| actor.may_read(Some(&found.workspace_id))))
}

/// The collection that a body or a query names, if the actor may see it.
pub(crate) async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Collection, ApiError> {
    lookup(connection, actor, id).await?.ok_or_else(|| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "unknown_collection",
            format!("There is no collection {id:?}"),
            "Look up the ids with GET /v1/collections",
        )
    })
}

/// The collection in a path.
async fn in_path(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Collection, ApiError> {
    lookup(connection, actor, id).await?.ok_or_else(|| {
        ApiError::not_found(
            format!("There is no collection {id}"),
            "Look up the ids with GET /v1/collections",
        )
    })
}

/// Those of a workspace, or all that the actor can see, workspace after workspace.
pub(crate) async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: Option<&str>,
) -> Result<Vec<Collection>, sqlx::Error> {
    sqlx::query_as(concat!(
        select_collections!(),
        " AND ($2::text IS NULL OR c.workspace_id = $2)
          AND ($3::text[] IS NULL OR c.workspace_id = ANY($3))
          ORDER BY lower(w.name), w.key, lower(c.name), c.id"
    ))
    .bind(&actor.organisation_id)
    .bind(workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// The only collection of a workspace, which is made when there is none yet. With more
/// than one it must be said which. The caller holds the lock of the organisation and
/// has checked that the actor may change the workspace.
pub(crate) async fn only(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: &str,
) -> Result<String, ApiError> {
    let mut found = list(connection, actor, Some(workspace_id)).await?;
    if found.len() > 1 {
        let choices: Vec<&str> = found.iter().map(|one| one.id.as_str()).collect();
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "collection_required",
            format!("Say which collection this is for: {}", choices.join(", ")),
            "Send collection with one of these ids. GET /v1/collections has their names.",
        ));
    }
    match found.pop() {
        Some(one) => Ok(one.id),
        None => Ok(insert(connection, actor, workspace_id, FIRST).await?),
    }
}

/// Where a page goes that moves to another workspace without naming a collection: the
/// one with the same name as the one it leaves, or else the first.
pub(crate) async fn counterpart(
    connection: &mut PgConnection,
    actor: &Actor,
    from: &str,
    workspace_id: &str,
) -> Result<String, ApiError> {
    let name = in_path(connection, actor, from).await?.name.to_lowercase();
    let found = list(connection, actor, Some(workspace_id)).await?;
    let same = found.iter().find(|one| one.name.to_lowercase() == name);
    match same.or(found.first()) {
        Some(one) => Ok(one.id.clone()),
        None => Ok(insert(connection, actor, workspace_id, FIRST).await?),
    }
}

async fn insert(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: &str,
    name: &str,
) -> Result<String, sqlx::Error> {
    let id = id::new("col");
    sqlx::query(
        "INSERT INTO collections (id, organisation_id, workspace_id, name, created_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&id)
    .bind(&actor.organisation_id)
    .bind(workspace_id)
    .bind(name)
    .bind(Utc::now())
    .execute(&mut *connection)
    .await?;
    let details = json!({ "name": name });
    audit::record(connection, actor, "collection.created", &id, details).await?;
    Ok(id)
}

/// Refuses a name that another collection of the workspace has.
async fn check_name(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: &str,
    own: Option<&str>,
    name: &str,
) -> Result<(), ApiError> {
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM collections
         WHERE organisation_id = $1 AND workspace_id = $2 AND lower(name) = lower($3)
           AND id IS DISTINCT FROM $4)",
    )
    .bind(&actor.organisation_id)
    .bind(workspace_id)
    .bind(name)
    .bind(own)
    .fetch_one(connection)
    .await?;
    if !taken {
        return Ok(());
    }
    Err(ApiError::conflict(
        "name_taken",
        format!("This workspace has a collection {name:?} already"),
        "Choose another name",
    ))
}

/// A person who is not an agent arranges the collections.
fn arranger(actor: &Actor) -> Result<(), ApiError> {
    actor.require("pages:write")?;
    actor.refuse_agent()?;
    actor.person()?;
    Ok(())
}

#[derive(Deserialize, Default)]
pub struct Of {
    /// The key of a workspace.
    pub workspace: Option<String>,
}

pub(crate) async fn find_all(
    pool: &PgPool,
    actor: &Actor,
    of: Of,
) -> Result<Vec<Collection>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let asked = of.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    Ok(list(&mut connection, actor, workspace.as_deref()).await?)
}

pub async fn get_all(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(of): Query<Of>,
) -> Result<Json<Value>, ApiError> {
    let items = find_all(&pool, &actor, of).await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewCollection {
    /// Left out is the only one.
    workspace: Option<String>,
    name: String,
}

pub async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(new): Body<NewCollection>,
) -> Result<(StatusCode, Json<Collection>), ApiError> {
    arranger(&actor)?;
    let name = required("name", &new.name, MAX_NAME)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let asked = new.workspace.as_deref();
    let workspace: Workspace = workspaces::for_new(&mut transaction, &actor, asked).await?;
    check_name(&mut transaction, &actor, &workspace.id, None, &name).await?;
    let id = insert(&mut transaction, &actor, &workspace.id, &name).await?;
    let made = in_path(&mut transaction, &actor, &id).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(made)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Renamed {
    name: String,
}

pub async fn patch(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Body(new): Body<Renamed>,
) -> Result<Json<Collection>, ApiError> {
    arranger(&actor)?;
    let name = required("name", &new.name, MAX_NAME)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let mut collection = in_path(&mut transaction, &actor, &id).await?;
    let workspace_id = collection.workspace_id.clone();
    actor.require_change(Some(&workspace_id))?;
    check_name(&mut transaction, &actor, &workspace_id, Some(&id), &name).await?;
    if collection.name != name {
        sqlx::query("UPDATE collections SET name = $3 WHERE organisation_id = $1 AND id = $2")
            .bind(&actor.organisation_id)
            .bind(&id)
            .bind(&name)
            .execute(&mut *transaction)
            .await?;
        let details = json!({ "name": name, "was": collection.name });
        audit::record(&mut transaction, &actor, "collection.changed", &id, details).await?;
        collection.name = name;
    }
    transaction.commit().await?;
    Ok(Json(collection))
}

/// Only an empty one, so that no page goes with it.
pub async fn delete(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    arranger(&actor)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let collection = in_path(&mut transaction, &actor, &id).await?;
    actor.require_change(Some(&collection.workspace_id))?;
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages
         WHERE organisation_id = $1 AND collection_id = $2)",
    )
    .bind(&actor.organisation_id)
    .bind(&id)
    .fetch_one(&mut *transaction)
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
        .bind(&id)
        .execute(&mut *transaction)
        .await?;
    let details = json!({ "name": collection.name });
    audit::record(&mut transaction, &actor, "collection.deleted", &id, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
