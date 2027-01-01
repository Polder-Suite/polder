//! The routes for changes.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query},
    workspaces,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;

use super::{
    domain::Details,
    store::{self, Change, Wanted},
};
use crate::{
    items::{self, Kind, lock_organisation},
    page::{self, Page},
    services,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewChange {
    title: String,
    version: Option<String>,
    url: Option<String>,
    /// Now, when it is left out.
    at: Option<DateTime<Utc>>,
}

/// `POST /v1/services/{key}/changes`, which is only for services.
pub async fn add(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(service): Path<String>,
    Body(new): Body<NewChange>,
) -> Result<(StatusCode, Json<Change>), ApiError> {
    let change = record(&pool, &actor, &service, Some(Kind::Service), new).await?;
    let change = change.ok_or_else(|| services::unknown(&service))?;
    Ok((StatusCode::CREATED, Json(change)))
}

/// `POST /v1/items/{key}/changes`.
pub async fn add_to_item(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(item): Path<String>,
    Body(new): Body<NewChange>,
) -> Result<(StatusCode, Json<Change>), ApiError> {
    let change = record(&pool, &actor, &item, None, new).await?;
    let change = change.ok_or_else(|| items::unknown(&item))?;
    Ok((StatusCode::CREATED, Json(change)))
}

/// `None` when there is no such item, of that kind if one is given.
async fn record(
    pool: &PgPool,
    actor: &Actor,
    item: &str,
    kind: Option<Kind>,
    new: NewChange,
) -> Result<Option<Change>, ApiError> {
    actor.require("changes:write")?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let at = store::workspace_of(&mut transaction, organisation, item, kind).await?;
    let Some(at) = at.filter(|at| actor.may_read(Some(at))) else {
        return Ok(None);
    };
    let workspace = actor.changeable_workspace(Some(&at))?;
    let details = Details::parse(new.title, new.version, new.url)?;
    let at = new.at.unwrap_or_else(Utc::now);
    let change = store::add(
        &mut transaction,
        organisation,
        &workspace,
        item,
        kind,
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

#[derive(Deserialize)]
pub struct Filter {
    since: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    service: Option<String>,
    /// The key of a workspace.
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Change>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

/// Newest first.
pub async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Change>, ApiError> {
    actor.require("services:read")?;
    let limit = page::limit(filter.limit);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let wanted = Wanted {
        since: filter.since,
        until: filter.until,
        service: filter.service,
        workspace_id: workspaces::filter(&mut connection, actor, asked).await?,
        cursor: filter.cursor,
    };
    let found = store::list(&mut connection, actor, &wanted, limit + 1).await?;
    Ok(Page::new(found, limit, |change| change.id.clone()))
}
