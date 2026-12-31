//! Items: services and every other thing. The logic here is shared with
//! `/v1/services`, which is a view of the items of kind `service`.

use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{
    audit,
    auth::{Actor, ActorKind},
    error::ApiError,
    http::{Body, Query, check_key, check_version, etag},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, PgPool};

use crate::impact::{Affected, Direction, KnownFrom, Relation, RelationType, affected};

pub const KINDS: [&str; 10] = [
    "service",
    "server",
    "cluster",
    "database",
    "queue",
    "storage",
    "domain",
    "certificate",
    "vendor",
    "other",
];
pub const LIFECYCLES: [&str; 3] = ["planned", "live", "retired"];

pub const SERVICE: &str = "service";
const RETIRED: &str = "retired";

const MAX_PROPERTIES: usize = 50;
const MAX_PROPERTY_TEXT: usize = 1000;

pub type Properties = Map<String, Value>;

/// What people and sources say together.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Item {
    pub key: String,
    /// The key of its workspace.
    pub workspace: String,
    pub name: String,
    pub description: Option<String>,
    pub owner: Option<String>,
    pub kind: String,
    pub properties: Value,
    pub lifecycle: String,
    /// Every source that knew this item stopped seeing it.
    pub missing: bool,
}

#[derive(Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct Filter {
    /// The key of a workspace.
    pub workspace: Option<String>,
    pub kind: Option<String>,
    pub owner: Option<String>,
    /// Retired items are left out when it is not given.
    pub lifecycle: Option<String>,
    /// One property, as `name:value`.
    pub property: Option<String>,
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Item>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

pub async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Item>, ApiError> {
    actor.require("services:read")?;
    if let Some(kind) = &filter.kind {
        one_of("kind", kind, &KINDS)?;
    }
    if let Some(lifecycle) = &filter.lifecycle {
        one_of("lifecycle", lifecycle, &LIFECYCLES)?;
    }
    let property = match &filter.property {
        Some(text) => Some(text.split_once(':').ok_or_else(|| {
            ApiError::invalid(
                format!("{text:?} is not a property filter"),
                "Write it as name:value, for example property=environment:production",
            )
        })?),
        None => None,
    };
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    let mut items: Vec<Item> = sqlx::query_as(
        "SELECT key, workspace, name, description, owner, kind, properties, lifecycle, missing
         FROM item_view
         WHERE organisation_id = $1 AND ($2::text IS NULL OR owner = $2)
           AND ($3::text IS NULL
                OR position(lower($3) IN lower(concat_ws(' ', key, name, description))) > 0)
           AND ($4::text IS NULL OR key > $4)
           AND ($6::text IS NULL OR kind = $6)
           AND CASE WHEN $7::text IS NULL THEN lifecycle <> 'retired' ELSE lifecycle = $7 END
           AND ($8::text IS NULL OR properties ->> $8 = $9)
           AND ($10::text IS NULL OR workspace_id = $10)
           AND ($11::text[] IS NULL OR workspace_id = ANY($11))
         ORDER BY key LIMIT $5",
    )
    .bind(&actor.organisation_id)
    .bind(filter.owner)
    .bind(filter.q)
    .bind(filter.cursor)
    .bind(limit + 1)
    .bind(filter.kind)
    .bind(filter.lifecycle)
    .bind(property.map(|(name, _)| name))
    .bind(property.map(|(_, value)| value))
    .bind(workspace)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = items.last().filter(|_| more).map(|item| item.key.clone());
    Ok(Page { items, next_cursor })
}

#[derive(Serialize, sqlx::FromRow)]
pub struct SeenBy {
    source: String,
    missing: bool,
    seen_at: DateTime<Utc>,
}

pub async fn sources(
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

/// A relation as one of its two items sees it.
#[derive(Serialize, sqlx::FromRow)]
struct Related {
    #[serde(rename = "type")]
    #[sqlx(rename = "type")]
    kind: RelationType,
    /// The item on the other side.
    item: String,
    known_from: KnownFrom,
    /// The source that saw it. Empty when a person declared it.
    source: Option<String>,
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("services:read")?;
    let mut connection = pool.acquire().await?;
    let organisation = &actor.organisation_id;
    let (item, version) = read(&mut connection, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    let sources = sources(&mut connection, organisation, &key).await?;
    let outgoing: Vec<Related> = sqlx::query_as(
        "SELECT type, target AS item, known_from, nullif(source, '') AS source FROM relations
         WHERE organisation_id = $1 AND relations.item = $2
           AND ($3::text[] IS NULL OR EXISTS (SELECT 1 FROM items i WHERE i.organisation_id = $1
                AND i.key = relations.target AND i.workspace_id = ANY($3)))
         ORDER BY type, target, relations.source",
    )
    .bind(organisation)
    .bind(&key)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    let incoming: Vec<Related> = sqlx::query_as(
        "SELECT type, item, known_from, nullif(source, '') AS source FROM relations
         WHERE organisation_id = $1 AND target = $2
           AND ($3::text[] IS NULL OR EXISTS (SELECT 1 FROM items i WHERE i.organisation_id = $1
                AND i.key = relations.item AND i.workspace_id = ANY($3)))
         ORDER BY type, relations.item, relations.source",
    )
    .bind(organisation)
    .bind(&key)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    // Read after the version: a save in between then makes `If-Match` fail.
    let set = set_by_hand(&mut connection, organisation, &key).await?;
    let mut body = json!(item);
    body["set_by_hand"] = json!(set);
    body["sources"] = json!(sources);
    body["relations"] = json!(outgoing);
    body["incoming"] = json!(incoming);
    Ok((etag(version), Json(body)))
}

/// The fields a person sets. An empty one is filled in by a source, if any.
#[derive(Deserialize, Serialize, Default, Clone)]
#[serde(deny_unknown_fields)]
pub struct SetByHand {
    /// The key of a workspace. Left out keeps the item where it is, or for a new one
    /// is the only workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    /// The key of a team.
    pub owner: Option<String>,
    pub kind: Option<String>,
    #[serde(default)]
    pub properties: Properties,
    /// Only people set it. Left out means `live`.
    pub lifecycle: Option<String>,
}

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<SetByHand>,
) -> Result<impl IntoResponse, ApiError> {
    let (item, version) = save(&pool, &actor, &key, &headers, None, |_| new).await?;
    Ok((etag(version), Json(item)))
}

/// `change` gets what people set before and returns what must be saved. With
/// `only` the item must be of that kind, when it exists.
pub async fn save(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    headers: &HeaderMap,
    only: Option<&str>,
    change: impl FnOnce(SetByHand) -> SetByHand,
) -> Result<(Item, i32), ApiError> {
    actor.require("services:write")?;
    let what = only.unwrap_or("item");
    check_key(what, key)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let at = workspace_of(&mut transaction, &actor.organisation_id, key).await?;
    if let Some(at) = &at {
        // A key that something hidden has can only be said to be taken.
        if !actor.may_read(Some(at)) {
            return Err(taken(key));
        }
        actor.require_change(Some(at))?;
    }
    let before = read(&mut transaction, actor, key).await?;
    if let (Some(only), Some((before, _))) = (only, &before) {
        check_kind(before, only)?;
    }
    check_version(headers, before.as_ref().map(|(_, version)| *version))?;
    let set = set_by_hand(&mut transaction, &actor.organisation_id, key).await?;
    let mut new = change(set);
    let lifecycle = new
        .lifecycle
        .get_or_insert_with(|| "live".to_owned())
        .clone();
    one_of("lifecycle", &lifecycle, &LIFECYCLES)?;
    if let Some(kind) = &new.kind {
        one_of("kind", kind, &KINDS)?;
    }
    check_properties(&new.properties)?;
    if let Some(owner) = &new.owner {
        let missing = unknown_teams(&mut transaction, &actor.organisation_id, &[owner]).await?;
        if !missing.is_empty() {
            return Err(ApiError::invalid(
                format!("There is no team {owner}"),
                "Create it first with PUT /v1/teams/{key}",
            ));
        }
    }
    let asked = new.workspace.as_deref();
    let workspace_id = match at {
        None => {
            workspaces::for_new(&mut transaction, actor, asked)
                .await?
                .id
        }
        Some(at) => match asked {
            None => at,
            Some(asked) => workspaces::move_to(&mut transaction, actor, &at, asked)
                .await?
                .map_or(at, |moved| moved.id),
        },
    };
    sqlx::query(
        "INSERT INTO items AS i
            (organisation_id, key, by_hand, name, description, owner, kind, properties, lifecycle,
             workspace_id)
         VALUES ($1, $2, true, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (organisation_id, key) DO UPDATE
         SET by_hand = true, name = excluded.name, description = excluded.description,
             owner = excluded.owner, kind = excluded.kind, properties = excluded.properties,
             lifecycle = excluded.lifecycle, workspace_id = excluded.workspace_id,
             version = i.version + 1",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(&new.name)
    .bind(&new.description)
    .bind(&new.owner)
    .bind(&new.kind)
    .bind(sqlx::types::Json(&new.properties))
    .bind(&lifecycle)
    .bind(&workspace_id)
    .execute(&mut *transaction)
    .await?;
    let (item, version) = read(&mut transaction, actor, key)
        .await?
        .ok_or_else(|| unknown(key))?;
    if let (ActorKind::Agent, Some((before, _))) = (actor.kind, before) {
        // Dropping the transaction undoes the change.
        check_agent_change(&before, &item)?;
    }
    let action = format!("{what}.saved");
    audit::record(&mut transaction, actor, &action, key, json!(new)).await?;
    transaction.commit().await?;
    Ok((item, version))
}

/// What an agent may not do to an item that exists.
fn check_agent_change(before: &Item, after: &Item) -> Result<(), ApiError> {
    let refused =
        |title: &str, fix: &str| Err(ApiError::forbidden("agent_not_allowed", title, fix));
    if before.owner != after.owner {
        // This changes who gets paged.
        let what = if before.kind == SERVICE {
            "a service"
        } else {
            "an item"
        };
        return refused(
            &format!("An agent cannot give {what} to another team by itself"),
            "Leave the owner as it is, or ask the person you act for to change it",
        );
    }
    if before.kind != after.kind {
        return refused(
            "An agent cannot change the kind of an item by itself",
            "Leave the kind as it is, or ask the person you act for to change it",
        );
    }
    if (before.lifecycle == RETIRED) != (after.lifecycle == RETIRED) {
        return refused(
            "An agent cannot retire an item or bring it back by itself",
            "Leave the lifecycle as it is, or ask the person you act for to change it",
        );
    }
    Ok(())
}

pub fn check_kind(item: &Item, only: &str) -> Result<(), ApiError> {
    if item.kind == only {
        return Ok(());
    }
    Err(ApiError::conflict(
        "other_kind",
        format!("{} is a {}, not a {only}", item.key, item.kind),
        format!("Use /v1/items/{}, or choose another key", item.key),
    ))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    #[serde(rename = "type")]
    pub kind: String,
    pub item: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Relations {
    pub relations: Vec<Target>,
}

/// Replaces everything that people declared. What sources saw stays.
pub async fn put_relations(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<Relations>,
) -> Result<Json<Value>, ApiError> {
    actor.require("services:write")?;
    let mut relations = new
        .relations
        .iter()
        .map(|target| Ok((relation_type(&target.kind)?, target.item.clone())))
        .collect::<Result<Vec<_>, ApiError>>()?;
    relations.sort();
    relations.dedup();
    replace_declared(&pool, &actor, &key, None, &relations).await?;
    let relations: Vec<Value> = relations
        .iter()
        .map(|(kind, item)| json!({ "type": kind, "item": item }))
        .collect();
    Ok(Json(json!({ "relations": relations })))
}

/// Replaces what people declared for an item. With `services`, the item must be a
/// service and only what it `needs` is replaced.
pub async fn replace_declared(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    services: Option<RelationType>,
    relations: &[(RelationType, String)],
) -> Result<(), ApiError> {
    actor.require("services:write")?;
    let what = if services.is_some() { SERVICE } else { "item" };
    if relations.iter().any(|(_, target)| target == key) {
        let (title, list) = match services {
            Some(_) => ("A service cannot depend on itself", "depends_on"),
            None => ("An item cannot be related to itself", "relations"),
        };
        return Err(ApiError::invalid(
            title,
            format!("Remove {key} from {list}"),
        ));
    }
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let (item, _) = read(&mut transaction, actor, key).await?.ok_or_else(|| {
        if services.is_some() {
            crate::services::unknown(key)
        } else {
            unknown(key)
        }
    })?;
    if services.is_some() {
        check_kind(&item, SERVICE)?;
    }
    let at = workspace_of(&mut transaction, &actor.organisation_id, key).await?;
    actor.require_change(at.as_deref())?;
    let targets: Vec<&str> = relations
        .iter()
        .map(|(_, target)| target.as_str())
        .collect();
    let missing = unknown_items(&mut transaction, actor, &targets).await?;
    if let Some(missing) = missing.first() {
        return Err(ApiError::invalid(
            format!("There is no {what} {missing}"),
            format!("Create it first with PUT /v1/{what}s/{{key}}"),
        ));
    }
    sqlx::query(
        "DELETE FROM relations
         WHERE organisation_id = $1 AND item = $2 AND known_from = 'declared'
           AND ($3::text IS NULL OR type = $3)
           -- Those to something hidden were not shown, so they were not sent back.
           AND ($4::text[] IS NULL OR EXISTS (SELECT 1 FROM items i WHERE i.organisation_id = $1
                AND i.key = relations.target AND i.workspace_id = ANY($4)))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(services)
    .bind(actor.readable())
    .execute(&mut *transaction)
    .await?;
    let kinds: Vec<&str> = relations.iter().map(|(kind, _)| type_name(*kind)).collect();
    sqlx::query(
        "INSERT INTO relations (organisation_id, item, type, target, known_from, source)
         SELECT $1, $2, type, target, 'declared', ''
         FROM unnest($3::text[], $4::text[]) AS declared (type, target)",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(&kinds)
    .bind(&targets)
    .execute(&mut *transaction)
    .await?;
    let (action, details) = match services {
        Some(_) => ("dependencies.saved", json!({ "depends_on": targets })),
        None => {
            let relations: Vec<Value> = relations
                .iter()
                .map(|(kind, item)| json!({ "type": kind, "item": item }))
                .collect();
            ("relations.saved", json!({ "relations": relations }))
        }
    };
    audit::record(&mut transaction, actor, action, key, details).await?;
    transaction.commit().await?;
    Ok(())
}

/// Only a retired item that no source sees.
pub async fn delete(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    actor.require("services:write")?;
    actor.refuse_agent()?;
    let mut transaction = pool.begin().await?;
    let organisation = &actor.organisation_id;
    lock_organisation(&mut transaction, organisation).await?;
    let (item, version) = read(&mut transaction, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    let at = workspace_of(&mut transaction, organisation, &key).await?;
    actor.require_change(at.as_deref())?;
    check_version(&headers, Some(version))?;
    if item.lifecycle != RETIRED {
        return Err(ApiError::conflict(
            "not_retired",
            format!("{key} is not retired"),
            "Set its lifecycle to retired first with PUT /v1/items/{key}",
        ));
    }
    let seen_by: Vec<String> = sources(&mut transaction, organisation, &key)
        .await?
        .into_iter()
        .filter(|source| !source.missing)
        .map(|source| source.source)
        .collect();
    if !seen_by.is_empty() {
        return Err(ApiError::conflict(
            "still_seen",
            format!("{key} is still seen by {}", seen_by.join(", ")),
            "Remove it there and let the source sync again, or keep it retired",
        ));
    }
    for statement in [
        "DELETE FROM relations WHERE organisation_id = $1 AND (item = $2 OR target = $2)",
        "DELETE FROM item_sources WHERE organisation_id = $1 AND item = $2",
        "DELETE FROM changes WHERE organisation_id = $1 AND service = $2",
        "DELETE FROM items WHERE organisation_id = $1 AND key = $2",
    ] {
        sqlx::query(statement)
            .bind(organisation)
            .bind(&key)
            .execute(&mut *transaction)
            .await?;
    }
    audit::record(&mut transaction, &actor, "item.deleted", &key, json!(item)).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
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
    pub kind: String,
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
        .ok_or_else(|| unknown(key))?;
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
    let mut connection = pool.acquire().await?;
    let Some((start, _)) = read(&mut connection, actor, key).await? else {
        return Ok(None);
    };
    let relations: Vec<Relation> = sqlx::query_as(
        // Only between items that can be seen, so that nothing is reached through one
        // that cannot.
        "SELECT item, target, type, known_from FROM relations r WHERE organisation_id = $1
           AND ($2::text[] IS NULL OR 2 = (SELECT count(*) FROM items i
                WHERE i.organisation_id = $1 AND i.key IN (r.item, r.target)
                  AND i.workspace_id = ANY($2)))",
    )
    .bind(&actor.organisation_id)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    let retired: Vec<String> = sqlx::query_scalar(
        "SELECT key FROM items WHERE organisation_id = $1 AND lifecycle = 'retired'",
    )
    .bind(&actor.organisation_id)
    .fetch_all(&mut *connection)
    .await?;
    let retired: HashSet<String> = retired.into_iter().collect();
    let depth = reach.depth.unwrap_or(3).clamp(1, 20);
    let found = affected(&relations, &retired, key, reach.direction, depth);
    let keys: Vec<&str> = found.iter().map(|item| item.key.as_str()).collect();
    let known: Vec<(String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT key, kind, owner, workspace FROM item_view WHERE organisation_id = $1 AND key = ANY($2)",
    )
    .bind(&actor.organisation_id)
    .bind(&keys)
    .fetch_all(&mut *connection)
    .await?;
    let known: HashMap<String, (String, Option<String>, String)> = known
        .into_iter()
        .map(|(key, kind, owner, workspace)| (key, (kind, owner, workspace)))
        .collect();
    let items = found
        .into_iter()
        .filter_map(
            |Affected {
                 key,
                 depth,
                 known_from,
             }| {
                let (kind, owner, workspace) = known.get(&key)?.clone();
                Some(Reached {
                    key,
                    workspace,
                    kind,
                    depth,
                    owner,
                    known_from,
                })
            },
        )
        .collect();
    Ok(Some((start, items)))
}

#[derive(Deserialize)]
pub struct Sync {
    /// For new items. An item can name its own.
    workspace: Option<String>,
    items: Vec<Synced>,
}

/// One item as a source sees it. Unknown fields are ignored, because machines
/// often send more.
#[derive(Deserialize)]
pub struct Synced {
    pub key: String,
    /// Only used when the item is new.
    pub workspace: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub owner: Option<String>,
    pub kind: Option<String>,
    pub properties: Option<Properties>,
    #[serde(default)]
    pub relations: Vec<Target>,
}

pub struct SyncResult {
    pub synced: usize,
    pub missing: Vec<String>,
    pub unknown_teams: Vec<String>,
    /// Targets of relations that are not items.
    pub unknown_items: Vec<String>,
}

pub async fn put_source(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(source): Path<String>,
    Body(Sync { workspace, items }): Body<Sync>,
) -> Result<Json<Value>, ApiError> {
    let result = sync(&pool, &actor, &source, "item", workspace, items, |result| {
        json!({
            "synced": result.synced,
            "missing": result.missing,
            "unknown_teams": result.unknown_teams,
            "unknown_items": result.unknown_items,
        })
    })
    .await?;
    Ok(Json(result))
}

/// Replaces everything one source knows. Leaves out teams and items that do not
/// exist and reports them, so one mistake cannot stop a sync. `answer` turns the
/// result into what the caller and the audit log get.
pub async fn sync(
    pool: &PgPool,
    actor: &Actor,
    source: &str,
    what: &str,
    workspace: Option<String>,
    mut items: Vec<Synced>,
    answer: impl FnOnce(SyncResult) -> Value,
) -> Result<Value, ApiError> {
    actor.require("sources:write")?;
    check_key("source", source)?;
    let mut relations: Vec<(&str, RelationType, &str)> = Vec::new();
    for item in &items {
        check_key(what, &item.key)?;
        let about = |error: ApiError| ApiError {
            title: format!("{}: {}", item.key, error.title),
            ..error
        };
        if let Some(kind) = &item.kind {
            one_of("kind", kind, &KINDS).map_err(about)?;
        }
        if let Some(properties) = &item.properties {
            check_properties(properties).map_err(about)?;
        }
        for target in &item.relations {
            let kind = relation_type(&target.kind).map_err(about)?;
            if target.item != item.key {
                relations.push((&item.key, kind, &target.item));
            }
        }
    }
    let from: Vec<String> = relations
        .iter()
        .map(|(from, ..)| (*from).to_owned())
        .collect();
    let types: Vec<&str> = relations
        .iter()
        .map(|(_, kind, _)| type_name(*kind))
        .collect();
    let to: Vec<String> = relations.iter().map(|(.., to)| (*to).to_owned()).collect();
    items.sort_by(|a, b| a.key.cmp(&b.key));
    if let Some(pair) = items.windows(2).find(|pair| pair[0].key == pair[1].key) {
        return Err(ApiError::invalid(
            format!("The {what} {} is in the list twice", pair[0].key),
            format!("Send every {what} once"),
        ));
    }

    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let owners: Vec<&String> = items.iter().filter_map(|i| i.owner.as_ref()).collect();
    let unknown_teams = unknown_teams(&mut transaction, &actor.organisation_id, &owners).await?;
    for item in &mut items {
        item.owner = item.owner.take().filter(|t| !unknown_teams.contains(t));
    }
    let keys: Vec<&str> = items.iter().map(|i| i.key.as_str()).collect();
    let names: Vec<Option<&str>> = items.iter().map(|i| i.name.as_deref()).collect();
    let descriptions: Vec<Option<&str>> = items.iter().map(|i| i.description.as_deref()).collect();
    let owners: Vec<Option<&str>> = items.iter().map(|i| i.owner.as_deref()).collect();
    let kinds: Vec<Option<&str>> = items.iter().map(|i| i.kind.as_deref()).collect();
    let properties: Vec<Value> = items
        .iter()
        .map(|i| Value::Object(i.properties.clone().unwrap_or_default()))
        .collect();

    check_known(&mut transaction, actor, &keys).await?;
    let asked = workspace.as_deref();
    let (new, workspaces) = workspaces_of_new(&mut transaction, actor, asked, &items).await?;
    sqlx::query(
        "INSERT INTO items (organisation_id, key, by_hand, workspace_id)
         SELECT $1, key, false, workspace_id
         FROM unnest($2::text[], $3::text[]) AS new (key, workspace_id)
         ON CONFLICT (organisation_id, key) DO NOTHING",
    )
    .bind(&actor.organisation_id)
    .bind(&new)
    .bind(&workspaces)
    .execute(&mut *transaction)
    .await?;
    let missing: Vec<String> = sqlx::query_scalar(
        "UPDATE item_sources SET missing = true
         WHERE organisation_id = $1 AND source = $2 AND NOT missing AND item <> ALL($3)
           AND ($4::text[] IS NULL OR EXISTS (SELECT 1 FROM items i WHERE i.organisation_id = $1
                AND i.key = item_sources.item AND i.workspace_id = ANY($4)))
         RETURNING item",
    )
    .bind(&actor.organisation_id)
    .bind(source)
    .bind(&keys)
    .bind(actor.changeable())
    .fetch_all(&mut *transaction)
    .await?;
    sqlx::query(
        "INSERT INTO item_sources
            (organisation_id, source, item, name, description, owner, kind, properties, seen_at)
         SELECT $1, $2, key, name, description, owner, kind, properties, now()
         FROM unnest($3::text[], $4::text[], $5::text[], $6::text[], $7::text[], $8::jsonb[])
            AS seen (key, name, description, owner, kind, properties)
         ON CONFLICT (organisation_id, source, item) DO UPDATE
         SET name = excluded.name, description = excluded.description, owner = excluded.owner,
             kind = excluded.kind, properties = excluded.properties,
             seen_at = excluded.seen_at, missing = false",
    )
    .bind(&actor.organisation_id)
    .bind(source)
    .bind(&keys)
    .bind(&names)
    .bind(&descriptions)
    .bind(&owners)
    .bind(&kinds)
    .bind(&properties)
    .execute(&mut *transaction)
    .await?;

    // Only what the sender may change, and never a relation to something hidden.
    sqlx::query(
        "DELETE FROM relations r WHERE organisation_id = $1 AND source = $2
           AND ($3::text[] IS NULL OR EXISTS (SELECT 1 FROM items i WHERE i.organisation_id = $1
                AND i.key = r.item AND i.workspace_id = ANY($3)))
           AND ($4::text[] IS NULL OR EXISTS (SELECT 1 FROM items i WHERE i.organisation_id = $1
                AND i.key = r.target AND i.workspace_id = ANY($4)))",
    )
    .bind(&actor.organisation_id)
    .bind(source)
    .bind(actor.changeable())
    .bind(actor.readable())
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "INSERT INTO relations (organisation_id, item, type, target, known_from, source)
         SELECT DISTINCT $1, seen.item, seen.type, seen.target,
             CASE seen.type WHEN 'needs' THEN 'traffic' ELSE 'found' END, $2
         FROM unnest($3::text[], $4::text[], $5::text[]) AS seen (item, type, target)
         JOIN items ON items.organisation_id = $1 AND items.key = seen.target
             AND ($6::text[] IS NULL OR items.workspace_id = ANY($6))",
    )
    .bind(&actor.organisation_id)
    .bind(source)
    .bind(&from)
    .bind(&types)
    .bind(&to)
    .bind(actor.readable())
    .execute(&mut *transaction)
    .await?;
    let targets: Vec<&str> = to.iter().map(String::as_str).collect();
    let unknown_items = unknown_items(&mut transaction, actor, &targets).await?;
    let result = answer(SyncResult {
        synced: items.len(),
        missing,
        unknown_teams,
        unknown_items,
    });
    audit::record(
        &mut transaction,
        actor,
        "source.synced",
        source,
        result.clone(),
    )
    .await?;
    transaction.commit().await?;
    Ok(result)
}

/// Refuses a sync that names an item that the sender may not change.
async fn check_known(
    connection: &mut PgConnection,
    actor: &Actor,
    keys: &[&str],
) -> Result<(), ApiError> {
    if actor.changeable().is_none() {
        return Ok(());
    }
    let known: Vec<(String, String)> = sqlx::query_as(
        "SELECT key, workspace_id FROM items WHERE organisation_id = $1 AND key = ANY($2)
         ORDER BY key",
    )
    .bind(&actor.organisation_id)
    .bind(keys)
    .fetch_all(connection)
    .await?;
    if let Some((key, _)) = known.iter().find(|(_, at)| !actor.may_read(Some(at))) {
        return Err(taken(key));
    }
    for (_, at) in &known {
        actor.require_change(Some(at))?;
    }
    Ok(())
}

/// The keys that are not items yet, and the id of the workspace of each. Where an item
/// is already stays, whatever a source says.
async fn workspaces_of_new(
    connection: &mut PgConnection,
    actor: &Actor,
    of_sync: Option<&str>,
    items: &[Synced],
) -> Result<(Vec<String>, Vec<String>), ApiError> {
    let keys: Vec<&str> = items.iter().map(|item| item.key.as_str()).collect();
    let known: Vec<String> =
        sqlx::query_scalar("SELECT key FROM items WHERE organisation_id = $1 AND key = ANY($2)")
            .bind(&actor.organisation_id)
            .bind(&keys)
            .fetch_all(&mut *connection)
            .await?;
    let known: HashSet<String> = known.into_iter().collect();
    let mut found: HashMap<Option<&str>, String> = HashMap::new();
    let (mut new, mut ids) = (Vec::new(), Vec::new());
    for item in items.iter().filter(|item| !known.contains(&item.key)) {
        let asked = item.workspace.as_deref().or(of_sync);
        let id = match found.get(&asked) {
            Some(id) => id.clone(),
            None => {
                let workspace = workspaces::for_new(connection, actor, asked)
                    .await
                    .map_err(|error| ApiError {
                        title: format!("{}: {}", item.key, error.title),
                        ..error
                    })?;
                found.insert(asked, workspace.id.clone());
                workspace.id
            }
        };
        new.push(item.key.clone());
        ids.push(id);
    }
    Ok((new, ids))
}

/// The item, when there is one that the actor can see.
pub async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<(Item, i32)>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct Row {
        #[sqlx(flatten)]
        item: Item,
        version: i32,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT * FROM item_view WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| (row.item, row.version)))
}

/// Also of an item that the caller may not see.
async fn workspace_of(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT workspace_id FROM items WHERE organisation_id = $1 AND key = $2")
        .bind(organisation_id)
        .bind(key)
        .fetch_optional(connection)
        .await
}

fn taken(key: &str) -> ApiError {
    ApiError::conflict(
        "key_taken",
        format!("The key {key} is taken"),
        "Choose another key",
    )
}

/// What `PUT` stored, so that a form can send it back without fixing what sources
/// say. Empty fields for an item that does not exist.
pub async fn set_by_hand(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<SetByHand, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct Row {
        name: Option<String>,
        description: Option<String>,
        owner: Option<String>,
        kind: Option<String>,
        properties: sqlx::types::Json<Properties>,
        lifecycle: String,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT name, description, owner, kind, properties, lifecycle FROM items
         WHERE organisation_id = $1 AND key = $2",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_optional(connection)
    .await?;
    Ok(row.map_or_else(SetByHand::default, |row| SetByHand {
        // Not sent back: leaving it out keeps the item where it is.
        workspace: None,
        name: row.name,
        description: row.description,
        owner: row.owner,
        kind: row.kind,
        properties: row.properties.0,
        lifecycle: Some(row.lifecycle),
    }))
}

fn one_of(what: &str, value: &str, allowed: &[&str]) -> Result<(), ApiError> {
    if allowed.contains(&value) {
        return Ok(());
    }
    Err(ApiError::invalid(
        format!("{value:?} is not a {what}"),
        format!("Use one of: {}", allowed.join(", ")),
    ))
}

fn relation_type(name: &str) -> Result<RelationType, ApiError> {
    let found = RelationType::ALL.iter().find(|(each, _)| *each == name);
    found.map(|(_, kind)| *kind).ok_or_else(|| {
        let names = RelationType::ALL.map(|(name, _)| name).join(", ");
        ApiError::invalid(
            format!("{name:?} is not a type of relation"),
            format!("Use one of: {names}"),
        )
    })
}

fn type_name(kind: RelationType) -> &'static str {
    RelationType::ALL
        .iter()
        .find(|(_, each)| *each == kind)
        .map_or("needs", |(name, _)| name)
}

/// A flat object with text, numbers and true or false.
fn check_properties(properties: &Properties) -> Result<(), ApiError> {
    if properties.len() > MAX_PROPERTIES {
        return Err(ApiError::invalid(
            "There are too many properties",
            format!("Use at most {MAX_PROPERTIES} on one item"),
        ));
    }
    for (name, value) in properties {
        check_key("property", name)?;
        let fits = match value {
            Value::String(text) => text.chars().count() <= MAX_PROPERTY_TEXT,
            Value::Number(_) | Value::Bool(_) => true,
            Value::Null | Value::Array(_) | Value::Object(_) => false,
        };
        if !fits {
            return Err(ApiError::invalid(
                format!("The value of the property {name} cannot be used"),
                format!(
                    "Use text of at most {MAX_PROPERTY_TEXT} characters, a number, true or false"
                ),
            ));
        }
    }
    Ok(())
}

async fn unknown_teams(
    connection: &mut PgConnection,
    organisation_id: &str,
    keys: &[&String],
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT asked FROM unnest($2::text[]) AS asked
         WHERE NOT EXISTS (SELECT 1 FROM teams WHERE organisation_id = $1 AND key = asked)
         ORDER BY asked",
    )
    .bind(organisation_id)
    .bind(keys)
    .fetch_all(connection)
    .await
}

/// Keys that are no item that the actor can see.
async fn unknown_items(
    connection: &mut PgConnection,
    actor: &Actor,
    keys: &[&str],
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT asked FROM unnest($2::text[]) AS asked
         WHERE NOT EXISTS (SELECT 1 FROM items WHERE organisation_id = $1 AND key = asked
             AND ($3::text[] IS NULL OR workspace_id = ANY($3)))
         ORDER BY asked",
    )
    .bind(&actor.organisation_id)
    .bind(keys)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// One change at a time per organisation, so that a sync and a person cannot collide.
pub async fn lock_organisation(
    connection: &mut PgConnection,
    organisation_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT 1 FROM organisations WHERE id = $1 FOR NO KEY UPDATE")
        .bind(organisation_id)
        .execute(connection)
        .await?;
    Ok(())
}

pub fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items, or create it with PUT /v1/items/{key}",
    )
}
