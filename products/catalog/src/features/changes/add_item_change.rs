//! Records a change of an item of any kind: `POST /v1/items/{key}/changes`.

use crate::{domain::change::Details, shared::lock_organisation};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use polder_core::{
    access::ChangeableWorkspace, audit, auth::Actor, error::ApiError, http::Body, id,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewChange {
    title: String,
    version: Option<String>,
    url: Option<String>,
    /// Now, when it is left out.
    at: Option<DateTime<Utc>>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Change {
    id: String,
    /// The key of the item.
    service: String,
    /// The key of the workspace of that item.
    workspace: String,
    at: DateTime<Utc>,
    title: String,
    version: Option<String>,
    url: Option<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(item): Path<String>,
    Body(new): Body<NewChange>,
) -> Result<(StatusCode, Json<Change>), ApiError> {
    let change = record(&pool, &actor, &item, new).await?;
    let change = change.ok_or_else(|| unknown(&item))?;
    Ok((StatusCode::CREATED, Json(change)))
}

/// `None` when there is no such item.
async fn record(
    pool: &PgPool,
    actor: &Actor,
    item: &str,
    new: NewChange,
) -> Result<Option<Change>, ApiError> {
    actor.require("changes:write")?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let at = workspace_of(&mut transaction, organisation, item).await?;
    let Some(at) = at.filter(|at| actor.may_read(Some(at))) else {
        return Ok(None);
    };
    let workspace = actor.changeable_workspace(Some(&at))?;
    let details = Details::parse(new.title, new.version, new.url)?;
    let at = new.at.unwrap_or_else(Utc::now);
    let change = insert(
        &mut transaction,
        organisation,
        &workspace,
        item,
        at,
        &details,
    )
    .await?;
    let Some(change) = change else {
        return Ok(None);
    };
    audit::record(
        &mut transaction,
        actor,
        "change.added",
        item,
        json!({ "id": change.id }),
    )
    .await?;
    transaction.commit().await?;
    Ok(Some(change))
}

/// The id of the workspace of the item. Also of one that the caller may not see.
async fn workspace_of(
    connection: &mut PgConnection,
    organisation_id: &str,
    item: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT workspace_id FROM items WHERE organisation_id = $1 AND key = $2")
        .bind(organisation_id)
        .bind(item)
        .fetch_optional(connection)
        .await
}

/// Adds a change to an item of this workspace.
async fn insert(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    item: &str,
    at: DateTime<Utc>,
    details: &Details,
) -> Result<Option<Change>, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO changes (id, organisation_id, service, at, title, version, url)
         SELECT $1, organisation_id, key, $4, $5, $6, $7 FROM item_view
         WHERE organisation_id = $2 AND key = $3
         RETURNING id, service, at, title, version, url,
             (SELECT w.key FROM items i JOIN workspaces w ON w.id = i.workspace_id
              WHERE i.organisation_id = changes.organisation_id AND i.key = changes.service)
                 AS workspace",
    )
    .bind(id::new("chg"))
    .bind(organisation_id)
    .bind(item)
    .bind(at)
    .bind(&details.title)
    .bind(&details.version)
    .bind(&details.url)
    .fetch_optional(connection)
    .await
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items, or create it with PUT /v1/items/{key}",
    )
}
