//! The routes for relations and impact, and what the tools and `/v1/services` do in the
//! same way.

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Path, State},
};
use polder_core::{
    audit,
    auth::Actor,
    domain::{Invalid, Key},
    error::ApiError,
    http::{Body, Query},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{
    domain::{Declared, Direction, KnownFrom, RelationType, affected},
    store::{self, Known},
};
use crate::{
    items::{self, Item, Kind, check_kind, lock_organisation},
    services,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    #[serde(rename = "type")]
    pub kind: String,
    pub item: String,
}

impl Target {
    pub fn parse(self) -> Result<(RelationType, String), Invalid> {
        Ok((RelationType::parse(&self.kind)?, self.item))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Relations {
    relations: Vec<Target>,
}

/// Replaces everything that people declared. What sources saw stays.
pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<Relations>,
) -> Result<Json<Value>, ApiError> {
    actor.require("services:write")?;
    let mut relations = new
        .relations
        .into_iter()
        .map(|target| {
            let (kind, item) = target.parse()?;
            Ok(Declared { kind, item })
        })
        .collect::<Result<Vec<_>, Invalid>>()?;
    relations.sort();
    relations.dedup();
    replace(&pool, &actor, &key, None, &relations).await?;
    Ok(Json(json!({ "relations": relations })))
}

/// Replaces what people declared that a service needs. The item must be a service, and
/// its relations of other types stay.
pub async fn replace_needs(
    pool: &PgPool,
    actor: &Actor,
    service: &str,
    needs: &[String],
) -> Result<(), ApiError> {
    let kind = RelationType::Needs;
    let needs: Vec<Declared> = needs
        .iter()
        .map(|item| Declared {
            kind,
            item: item.clone(),
        })
        .collect();
    replace(pool, actor, service, Some(kind), &needs).await
}

/// With `services`, the item must be a service and only what it `needs` is replaced.
async fn replace(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    services: Option<RelationType>,
    relations: &[Declared],
) -> Result<(), ApiError> {
    actor.require("services:write")?;
    let what = services.map_or("item", |_| Kind::Service.as_str());
    if relations.iter().any(|relation| relation.item == key) {
        let (title, list) = match services {
            Some(_) => ("A service cannot depend on itself", "depends_on"),
            None => ("An item cannot be related to itself", "relations"),
        };
        return Err(ApiError::invalid(
            title,
            format!("Remove {key} from {list}"),
        ));
    }
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let (item, _) = items::read(&mut transaction, actor, key)
        .await?
        .ok_or_else(|| match services {
            Some(_) => services::unknown(key),
            None => items::unknown(key),
        })?;
    if services.is_some() {
        check_kind(&item, Kind::Service)?;
    }
    let at = items::workspace_of(&mut transaction, organisation, key).await?;
    let workspace = actor.changeable_workspace(at.as_deref())?;
    let targets: Vec<&str> = relations
        .iter()
        .map(|relation| relation.item.as_str())
        .collect();
    let missing =
        store::missing_items(&mut transaction, organisation, &workspace, &targets).await?;
    if let Some(missing) = missing.first() {
        return Err(ApiError::invalid(
            format!("There is no {what} {missing}"),
            format!("Create it first with PUT /v1/{what}s/{{key}}"),
        ));
    }
    let found = relations
        .iter()
        .map(|relation| Ok((relation.kind, Key::parse(what, &relation.item)?)))
        .collect::<Result<Vec<_>, Invalid>>()?;
    store::replace_declared(
        &mut transaction,
        organisation,
        &workspace,
        &item.key,
        services,
        &found,
    )
    .await?;
    let (action, details) = match services {
        Some(_) => ("dependencies.saved", json!({ "depends_on": targets })),
        None => ("relations.saved", json!({ "relations": relations })),
    };
    audit::record(&mut transaction, actor, action, key, details).await?;
    transaction.commit().await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct Reach {
    #[serde(default)]
    pub direction: Direction,
    pub depth: Option<u32>,
}

/// One item that is reached, with what is known about it.
#[derive(Serialize)]
pub struct Reached {
    pub key: String,
    pub workspace: String,
    pub kind: Kind,
    pub depth: u32,
    pub owner: Option<String>,
    pub known_from: KnownFrom,
}

pub async fn get_impact(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(reach): Query<Reach>,
) -> Result<Json<Value>, ApiError> {
    impact_of_item(&pool, &actor, &key, reach).await.map(Json)
}

pub async fn impact_of_item(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    reach: Reach,
) -> Result<Value, ApiError> {
    let direction = reach.direction;
    let (_, items) = impact(pool, actor, key, reach)
        .await?
        .ok_or_else(|| items::unknown(key))?;
    Ok(json!({ "item": key, "direction": direction, "items": items }))
}

/// `None` when there is no such item.
pub async fn impact(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    reach: Reach,
) -> Result<Option<(Item, Vec<Reached>)>, ApiError> {
    actor.require("services:read")?;
    let organisation = &actor.organisation_id;
    let mut connection = pool.acquire().await?;
    let Some((start, _)) = items::read(&mut connection, actor, key).await? else {
        return Ok(None);
    };
    let relations = store::around(&mut connection, organisation, key).await?;
    let retired = store::retired(&mut connection, organisation).await?;
    let retired: HashSet<String> = retired.into_iter().collect();
    let depth = reach.depth.unwrap_or(3).clamp(1, 20);
    let found = affected(&relations, &retired, key, reach.direction, depth);
    let keys: Vec<&str> = found.iter().map(|item| item.key.as_str()).collect();
    let known = store::known(&mut connection, organisation, &keys).await?;
    let mut known: HashMap<String, Known> = known
        .into_iter()
        .map(|item| (item.key.clone(), item))
        .collect();
    let reached = found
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
    Ok(Some((start, reached)))
}
