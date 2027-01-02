//! What is affected when an item breaks: `GET /v1/items/{key}/impact` and the tool
//! `what_breaks_if`.

use std::collections::{HashMap, HashSet};

use crate::domain::{
    item::Kind,
    relation::{Direction, KnownFrom, Relation, affected},
};
use axum::{
    Json,
    extract::{Path, State},
};
use polder_core::{
    auth::Actor,
    error::ApiError,
    http::Query,
    mcp::{Tool, parse},
};
use serde::{Deserialize, Serialize};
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
    walk(&pool, &actor, &key, reach).await.map(Json)
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "what_breaks_if",
        description: "What is affected if this service or other item goes down? \
                      depth 1 uses it directly.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "item": {
                    "type": "string",
                    "description": "The key, for example checkout-api or cluster-1",
                },
                "depth": { "type": "integer", "minimum": 1, "maximum": 20, "default": 3 },
            },
            "required": ["item"],
        }),
        read_only: true,
    }
}

#[derive(Deserialize)]
struct WhatBreaks {
    /// `service` is the name it had when there were only services.
    #[serde(alias = "service")]
    item: String,
    depth: Option<u32>,
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let WhatBreaks { item, depth } = parse(arguments)?;
    let reach = Reach {
        direction: Direction::Up,
        depth,
    };
    walk(pool, actor, &item, reach).await
}

/// One item that is reached, with what is known about it.
#[derive(Serialize)]
struct Reached {
    key: String,
    workspace: String,
    kind: Kind,
    depth: u32,
    owner: Option<String>,
    known_from: KnownFrom,
}

async fn walk(pool: &PgPool, actor: &Actor, key: &str, reach: Reach) -> Result<Value, ApiError> {
    actor.require("services:read")?;
    let organisation = &actor.organisation_id;
    let mut connection = pool.acquire().await?;
    if !is_visible(&mut connection, actor, key).await? {
        return Err(unknown(key));
    }
    let relations = around(&mut connection, organisation, key).await?;
    let retired = retired(&mut connection, organisation).await?;
    let retired: HashSet<String> = retired.into_iter().collect();
    let depth = reach.depth.unwrap_or(3).clamp(1, 20);
    let found = affected(&relations, &retired, key, reach.direction, depth);
    let keys: Vec<&str> = found.iter().map(|item| item.key.as_str()).collect();
    let known = known(&mut connection, organisation, &keys).await?;
    let mut known: HashMap<String, Known> = known
        .into_iter()
        .map(|item| (item.key.clone(), item))
        .collect();
    let items: Vec<Reached> = found
        .into_iter()
        .filter_map(|item| {
            let about = known.remove(&item.key)?;
            Some(Reached {
                key: item.key,
                workspace: about.workspace,
                kind: about.kind,
                depth: item.depth,
                owner: about.owner,
                known_from: item.known_from,
            })
        })
        .collect();
    Ok(json!({ "item": key, "direction": reach.direction, "items": items }))
}

async fn is_visible(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM item_view WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3)))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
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

/// What is shown of an item that is reached.
#[derive(sqlx::FromRow)]
struct Known {
    key: String,
    kind: Kind,
    owner: Option<String>,
    /// The key of its workspace.
    workspace: String,
}

/// Only for keys that were reached from an item that the actor can see.
async fn known(
    connection: &mut PgConnection,
    organisation_id: &str,
    keys: &[&str],
) -> Result<Vec<Known>, sqlx::Error> {
    sqlx::query_as(
        "SELECT key, kind, owner, workspace FROM item_view
         WHERE organisation_id = $1 AND key = ANY($2)",
    )
    .bind(organisation_id)
    .bind(keys)
    .fetch_all(connection)
    .await
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items, or create it with PUT /v1/items/{key}",
    )
}
