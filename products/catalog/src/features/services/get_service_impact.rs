//! What is affected when a service breaks: `GET /v1/services/{key}/impact`.
//!
//! The whole map is walked, and only the services in it are listed.

use std::collections::{HashMap, HashSet};

use crate::domain::{
    item::Kind,
    relation::{Direction, Relation, affected},
};
use axum::{
    Json,
    extract::{Path, State},
};
use polder_core::{auth::Actor, error::ApiError, http::Query};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
pub(super) struct Reach {
    #[serde(default)]
    direction: Direction,
    depth: Option<u32>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(reach): Query<Reach>,
) -> Result<Json<Value>, ApiError> {
    actor.require("services:read")?;
    let organisation = &actor.organisation_id;
    let mut connection = pool.acquire().await?;
    if !is_visible_service(&mut connection, &actor, &key).await? {
        return Err(unknown(&key));
    }
    let relations = around(&mut connection, organisation, &key).await?;
    let retired = retired(&mut connection, organisation).await?;
    let retired: HashSet<String> = retired.into_iter().collect();
    let depth = reach.depth.unwrap_or(3).clamp(1, 20);
    let found = affected(&relations, &retired, &key, reach.direction, depth);
    let keys: Vec<&str> = found.iter().map(|item| item.key.as_str()).collect();
    let mut services = services_among(&mut connection, organisation, &keys).await?;
    let services: Vec<Value> = found
        .into_iter()
        .filter_map(|item| {
            let (workspace, owner) = services.remove(&item.key)?;
            Some(json!({
                "key": item.key,
                "workspace": workspace,
                "depth": item.depth,
                "owner": owner,
                "known_from": item.known_from,
            }))
        })
        .collect();
    Ok(Json(
        json!({ "service": key, "direction": reach.direction, "items": services }),
    ))
}

async fn is_visible_service(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM item_view
         WHERE organisation_id = $1 AND key = $2 AND kind = $4
           AND ($3::text[] IS NULL OR workspace_id = ANY($3)))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .bind(Kind::Service)
    .fetch_one(connection)
    .await
}

/// Every relation in the workspace of this item. Nothing relates two workspaces, so
/// these are enough to walk from it.
async fn around(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<Relation>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.item, r.target, r.type, r.known_from FROM relations r
         JOIN items i ON i.organisation_id = r.organisation_id AND i.key = r.item
         WHERE r.organisation_id = $1 AND i.workspace_id =
            (SELECT workspace_id FROM items WHERE organisation_id = $1 AND key = $2)",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// The keys of the retired items.
async fn retired(
    connection: &mut PgConnection,
    organisation_id: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT key FROM items WHERE organisation_id = $1 AND lifecycle = 'retired'")
        .bind(organisation_id)
        .fetch_all(connection)
        .await
}

/// The workspace and owner of each service among `keys`. Only for keys that were reached
/// from a service that the actor can see.
async fn services_among(
    connection: &mut PgConnection,
    organisation_id: &str,
    keys: &[&str],
) -> Result<HashMap<String, (String, Option<String>)>, sqlx::Error> {
    let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT key, workspace, owner FROM item_view
         WHERE organisation_id = $1 AND key = ANY($2) AND kind = 'service'",
    )
    .bind(organisation_id)
    .bind(keys)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(key, workspace, owner)| (key, (workspace, owner)))
        .collect())
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no service {key}"),
        "Find it with GET /v1/services, or create it with PUT /v1/services/{key}",
    )
}
