//! Records a change of a service: `POST /v1/services/{key}/changes`.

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
    /// The key of the service.
    service: String,
    /// The key of the workspace of that service.
    workspace: String,
    at: DateTime<Utc>,
    title: String,
    version: Option<String>,
    url: Option<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(service): Path<String>,
    Body(new): Body<NewChange>,
) -> Result<(StatusCode, Json<Change>), ApiError> {
    let change = record(&pool, &actor, &service, new).await?;
    let change = change.ok_or_else(|| unknown(&service))?;
    Ok((StatusCode::CREATED, Json(change)))
}

/// `None` when there is no such service.
async fn record(
    pool: &PgPool,
    actor: &Actor,
    service: &str,
    new: NewChange,
) -> Result<Option<Change>, ApiError> {
    actor.require("changes:write")?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let at = workspace_of(&mut transaction, organisation, service).await?;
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
        service,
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
        service,
        json!({ "id": change.id }),
    )
    .await?;
    transaction.commit().await?;
    Ok(Some(change))
}

/// The id of the workspace of the service. Also of one that the caller may not see.
async fn workspace_of(
    connection: &mut PgConnection,
    organisation_id: &str,
    service: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT workspace_id FROM item_view
         WHERE organisation_id = $1 AND key = $2 AND kind = 'service'",
    )
    .bind(organisation_id)
    .bind(service)
    .fetch_optional(connection)
    .await
}

/// Adds a change to a service of this workspace.
async fn insert(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    service: &str,
    at: DateTime<Utc>,
    details: &Details,
) -> Result<Option<Change>, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO changes (id, organisation_id, service, at, title, version, url)
         SELECT $1, organisation_id, key, $4, $5, $6, $7 FROM item_view
         WHERE organisation_id = $2 AND key = $3 AND kind = 'service'
         RETURNING id, service, at, title, version, url,
             (SELECT w.key FROM items i JOIN workspaces w ON w.id = i.workspace_id
              WHERE i.organisation_id = changes.organisation_id AND i.key = changes.service)
                 AS workspace",
    )
    .bind(id::new("chg"))
    .bind(organisation_id)
    .bind(service)
    .bind(at)
    .bind(&details.title)
    .bind(&details.version)
    .bind(&details.url)
    .fetch_optional(connection)
    .await
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no service {key}"),
        "Find it with GET /v1/services, or create it with PUT /v1/services/{key}",
    )
}
