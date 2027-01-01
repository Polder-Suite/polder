//! The queries on collections.

use axum::http::StatusCode;
use chrono::Utc;
use polder_core::{access::ChangeableWorkspace, audit, auth::Actor, error::ApiError, id};
use serde_json::json;
use sqlx::PgConnection;

use super::domain::{Collection, CollectionName, first, same_or_first};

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
pub(super) async fn in_path(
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
pub(super) async fn list(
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

/// The id of the only collection of a workspace, which is made when there is none yet.
/// With more than one it must be said which. The caller holds the lock of the
/// organisation.
pub(crate) async fn only(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
) -> Result<String, ApiError> {
    let mut found = list(connection, actor, workspace.id()).await?;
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
        None => Ok(insert(connection, actor, workspace, &first()?).await?),
    }
}

/// Where a page goes that moves to another workspace without naming a collection: the
/// one with the same name as the one it leaves, or else the first. Returns its id.
pub(crate) async fn counterpart(
    connection: &mut PgConnection,
    actor: &Actor,
    from: &str,
    workspace: &ChangeableWorkspace,
) -> Result<String, ApiError> {
    let left = in_path(connection, actor, from).await?;
    let found = list(connection, actor, workspace.id()).await?;
    match same_or_first(&left.name, &found) {
        Some(one) => Ok(one.id.clone()),
        None => Ok(insert(connection, actor, workspace, &first()?).await?),
    }
}

/// Returns the id.
pub(super) async fn insert(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    name: &CollectionName,
) -> Result<String, sqlx::Error> {
    let id = id::new("col");
    sqlx::query(
        "INSERT INTO collections (id, organisation_id, workspace_id, name, created_at)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(&id)
    .bind(&actor.organisation_id)
    .bind(workspace.id())
    .bind(name)
    .bind(Utc::now())
    .execute(&mut *connection)
    .await?;
    let details = json!({ "name": name });
    audit::record(connection, actor, "collection.created", &id, details).await?;
    Ok(id)
}

/// Refuses a name that another collection of the workspace has. `own` is the id of the
/// one that gets the name.
pub(super) async fn check_free(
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

/// The workspace is only asked for as the proof that it may be changed.
pub(super) async fn rename(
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

/// Only an empty one, so that no page goes with it. The workspace is the proof that it
/// may be changed.
pub(super) async fn delete(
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
