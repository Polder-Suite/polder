//! One service with its sources and what it needs: `GET /v1/services/{key}`.

use crate::domain::item::Description;
use axum::{
    Json,
    extract::{Path, State},
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{
    auth::Actor,
    domain::{Key, Name},
    error::ApiError,
    http::etag,
};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool};

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("services:read")?;
    let mut connection = pool.acquire().await?;
    let organisation = &actor.organisation_id;
    let (service, version) = read(&mut connection, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    let sources = seen_by(&mut connection, organisation, &key).await?;
    let declared = declared_needs(&mut connection, organisation, &key).await?;
    // Read after the version: a save in between then makes `If-Match` fail.
    let set = set_by_hand(&mut connection, organisation, &key).await?;
    let mut body = json!(service);
    body["set_by_hand"] = json!(set);
    body["sources"] = json!(sources);
    body["depends_on"] = json!(declared);
    Ok((etag(version), Json(body)))
}

#[derive(Serialize, sqlx::FromRow)]
struct Service {
    key: Key,
    /// The key of its workspace.
    workspace: String,
    name: String,
    description: Option<String>,
    owner: Option<Key>,
    /// Every source that knew this service stopped seeing it.
    missing: bool,
}

/// The service and its version, when there is one that the actor can see.
async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<(Service, i32)>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct Row {
        #[sqlx(flatten)]
        service: Service,
        version: i32,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT key, workspace, name, description, owner, missing, version FROM item_view
         WHERE organisation_id = $1 AND key = $2 AND kind = 'service'
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| (row.service, row.version)))
}

/// What people set of a service.
#[derive(Default, Serialize, sqlx::FromRow)]
struct SetByHand {
    name: Option<Name>,
    description: Option<Description>,
    owner: Option<Key>,
}

async fn set_by_hand(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<SetByHand, sqlx::Error> {
    let row = sqlx::query_as(
        "SELECT name, description, owner FROM items WHERE organisation_id = $1 AND key = $2",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_optional(connection)
    .await?;
    Ok(row.unwrap_or_default())
}

#[derive(Serialize, sqlx::FromRow)]
struct SeenBy {
    source: String,
    missing: bool,
    seen_at: DateTime<Utc>,
}

/// The sources that know or knew this service, by name.
async fn seen_by(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<SeenBy>, sqlx::Error> {
    sqlx::query_as(
        "SELECT source, missing, seen_at FROM item_sources
         WHERE organisation_id = $1 AND item = $2 ORDER BY source",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// The keys of what people said that this service needs.
async fn declared_needs(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT target FROM relations
         WHERE organisation_id = $1 AND item = $2 AND type = 'needs' AND known_from = 'declared'
         ORDER BY target",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no service {key}"),
        "Find it with GET /v1/services, or create it with PUT /v1/services/{key}",
    )
}
