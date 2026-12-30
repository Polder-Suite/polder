use std::collections::HashMap;

use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{
    audit,
    auth::{Actor, ActorKind},
    error::ApiError,
    http::{Body, Query, check_key, check_version, etag},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::impact::{Dependency, Direction, affected};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Service {
    pub key: String,
    pub name: String,
    pub description: Option<String>,
    pub owner: Option<String>,
    /// Every source that knew this service stopped seeing it.
    pub missing: bool,
}

#[derive(Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct Filter {
    pub owner: Option<String>,
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Service>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

pub async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Service>, ApiError> {
    actor.require("services:read")?;
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let mut items: Vec<Service> = sqlx::query_as(
        "SELECT key, name, description, owner, missing FROM service_view
         WHERE workspace_id = $1 AND ($2::text IS NULL OR owner = $2)
           AND ($3::text IS NULL
                OR position(lower($3) IN lower(concat_ws(' ', key, name, description))) > 0)
           AND ($4::text IS NULL OR key > $4)
         ORDER BY key LIMIT $5",
    )
    .bind(&actor.workspace_id)
    .bind(filter.owner)
    .bind(filter.q)
    .bind(filter.cursor)
    .bind(limit + 1)
    .fetch_all(pool)
    .await?;
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = items.last().filter(|_| more).map(|item| item.key.clone());
    Ok(Page { items, next_cursor })
}

#[derive(Serialize, sqlx::FromRow)]
struct SeenBy {
    source: String,
    missing: bool,
    seen_at: DateTime<Utc>,
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("services:read")?;
    let mut connection = pool.acquire().await?;
    let (service, version) = read(&mut connection, &actor.workspace_id, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    let sources: Vec<SeenBy> = sqlx::query_as(
        "SELECT source, missing, seen_at FROM service_sources
         WHERE workspace_id = $1 AND service = $2 ORDER BY source",
    )
    .bind(&actor.workspace_id)
    .bind(&key)
    .fetch_all(&mut *connection)
    .await?;
    let declared: Vec<String> = sqlx::query_scalar(
        "SELECT needs FROM dependencies
         WHERE workspace_id = $1 AND service = $2 AND known_from = 'declared' ORDER BY needs",
    )
    .bind(&actor.workspace_id)
    .bind(&key)
    .fetch_all(&mut *connection)
    .await?;
    // What `PUT` stored, so that a form can send it back without fixing what sources say.
    // Read after the version: a save in between then makes `If-Match` fail.
    let set = set_by_hand(&mut connection, &actor.workspace_id, &key).await?;
    let mut body = json!(service);
    body["set_by_hand"] = json!(set);
    body["sources"] = json!(sources);
    body["depends_on"] = json!(declared);
    Ok((etag(version), Json(body)))
}

/// The fields a person sets. An empty one is filled in by a source, if any.
#[derive(Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct NewService {
    pub name: Option<String>,
    pub description: Option<String>,
    /// The key of a team.
    pub owner: Option<String>,
}

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewService>,
) -> Result<impl IntoResponse, ApiError> {
    let (service, version) = save(&pool, &actor, &key, &headers, |_| new).await?;
    Ok((etag(version), Json(service)))
}

/// `change` gets what people set before and returns what must be saved.
pub async fn save(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    headers: &HeaderMap,
    change: impl FnOnce(NewService) -> NewService,
) -> Result<(Service, i32), ApiError> {
    actor.require("services:write")?;
    check_key("service", key)?;
    let mut transaction = pool.begin().await?;
    lock_workspace(&mut transaction, &actor.workspace_id).await?;
    let before = read(&mut transaction, &actor.workspace_id, key).await?;
    check_version(headers, before.as_ref().map(|(_, version)| *version))?;
    let set = set_by_hand(&mut transaction, &actor.workspace_id, key).await?;
    let new = change(set);
    if let Some(owner) = &new.owner {
        let missing = unknown_teams(&mut transaction, &actor.workspace_id, &[owner]).await?;
        if !missing.is_empty() {
            return Err(ApiError::invalid(
                format!("There is no team {owner}"),
                "Create it first with PUT /v1/teams/{key}",
            ));
        }
    }
    sqlx::query(
        "INSERT INTO services AS s (workspace_id, key, by_hand, name, description, owner)
         VALUES ($1, $2, true, $3, $4, $5)
         ON CONFLICT (workspace_id, key) DO UPDATE
         SET by_hand = true, name = excluded.name, description = excluded.description,
             owner = excluded.owner, version = s.version + 1",
    )
    .bind(&actor.workspace_id)
    .bind(key)
    .bind(&new.name)
    .bind(&new.description)
    .bind(&new.owner)
    .execute(&mut *transaction)
    .await?;
    let (service, version) = read(&mut transaction, &actor.workspace_id, key)
        .await?
        .ok_or_else(|| unknown(key))?;
    if let (ActorKind::Agent, Some((before, _))) = (actor.kind, before)
        && before.owner != service.owner
    {
        // This changes who gets paged. Dropping the transaction undoes the change.
        return Err(ApiError::forbidden(
            "agent_not_allowed",
            "An agent cannot give a service to another team by itself",
            "Leave the owner as it is, or ask the person you act for to change it",
        ));
    }
    audit::record(&mut transaction, actor, "service.saved", key, json!(new)).await?;
    transaction.commit().await?;
    Ok((service, version))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    depends_on: Vec<String>,
}

/// Replaces what people declared. What sources saw stays.
pub async fn put_dependencies(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(mut new): Body<Needs>,
) -> Result<Json<Needs>, ApiError> {
    actor.require("services:write")?;
    new.depends_on.sort();
    new.depends_on.dedup();
    if new.depends_on.contains(&key) {
        return Err(ApiError::invalid(
            "A service cannot depend on itself",
            format!("Remove {key} from depends_on"),
        ));
    }
    let mut transaction = pool.begin().await?;
    lock_workspace(&mut transaction, &actor.workspace_id).await?;
    let mut keys = new.depends_on.clone();
    keys.push(key.clone());
    let known: Vec<String> =
        sqlx::query_scalar("SELECT key FROM services WHERE workspace_id = $1 AND key = ANY($2)")
            .bind(&actor.workspace_id)
            .bind(&keys)
            .fetch_all(&mut *transaction)
            .await?;
    if !known.contains(&key) {
        return Err(unknown(&key));
    }
    if let Some(missing) = keys.iter().find(|key| !known.contains(key)) {
        return Err(ApiError::invalid(
            format!("There is no service {missing}"),
            "Create it first with PUT /v1/services/{key}",
        ));
    }
    sqlx::query(
        "DELETE FROM dependencies
         WHERE workspace_id = $1 AND service = $2 AND known_from = 'declared'",
    )
    .bind(&actor.workspace_id)
    .bind(&key)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "INSERT INTO dependencies (workspace_id, service, needs, known_from, source)
         SELECT $1, $2, needs, 'declared', '' FROM unnest($3::text[]) AS needs",
    )
    .bind(&actor.workspace_id)
    .bind(&key)
    .bind(&new.depends_on)
    .execute(&mut *transaction)
    .await?;
    audit::record(
        &mut transaction,
        &actor,
        "dependencies.saved",
        &key,
        json!(new),
    )
    .await?;
    transaction.commit().await?;
    Ok(Json(new))
}

#[derive(Deserialize)]
pub struct Reach {
    #[serde(default)]
    pub direction: Direction,
    pub depth: Option<u32>,
}

pub async fn get_impact(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(reach): Query<Reach>,
) -> Result<Json<Value>, ApiError> {
    impact(&pool, &actor, &key, reach).await.map(Json)
}

pub async fn impact(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    reach: Reach,
) -> Result<Value, ApiError> {
    actor.require("services:read")?;
    let mut connection = pool.acquire().await?;
    read(&mut connection, &actor.workspace_id, key)
        .await?
        .ok_or_else(|| unknown(key))?;
    let dependencies: Vec<Dependency> = sqlx::query_as(
        "SELECT service, needs, known_from FROM dependencies WHERE workspace_id = $1",
    )
    .bind(&actor.workspace_id)
    .fetch_all(&mut *connection)
    .await?;
    let depth = reach.depth.unwrap_or(3).clamp(1, 20);
    let found = affected(&dependencies, key, reach.direction, depth);
    let keys: Vec<&str> = found.iter().map(|item| item.key.as_str()).collect();
    let owners: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT key, owner FROM service_view WHERE workspace_id = $1 AND key = ANY($2)",
    )
    .bind(&actor.workspace_id)
    .bind(&keys)
    .fetch_all(&mut *connection)
    .await?;
    let owners: HashMap<String, Option<String>> = owners.into_iter().collect();
    let items: Vec<Value> = found
        .iter()
        .map(|item| {
            json!({
                "key": item.key,
                "depth": item.depth,
                "owner": owners.get(&item.key),
                "known_from": item.known_from,
            })
        })
        .collect();
    Ok(json!({ "service": key, "direction": reach.direction, "items": items }))
}

#[derive(Deserialize)]
pub struct Sync {
    services: Vec<SyncedService>,
}

/// Unknown fields are ignored, because machines often send more.
#[derive(Deserialize)]
struct SyncedService {
    key: String,
    name: Option<String>,
    description: Option<String>,
    owner: Option<String>,
    /// Other services it was seen talking to.
    #[serde(default)]
    depends_on: Vec<String>,
}

/// Replaces everything one source knows. Leaves out teams and dependencies
/// that do not exist and reports them, so one mistake cannot stop a sync.
pub async fn sync(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(source): Path<String>,
    Body(Sync { mut services }): Body<Sync>,
) -> Result<Json<Value>, ApiError> {
    actor.require("sources:write")?;
    check_key("source", &source)?;
    for service in &services {
        check_key("service", &service.key)?;
    }
    services.sort_by(|a, b| a.key.cmp(&b.key));
    if let Some(pair) = services.windows(2).find(|pair| pair[0].key == pair[1].key) {
        return Err(ApiError::invalid(
            format!("The service {} is in the list twice", pair[0].key),
            "Send every service once",
        ));
    }

    let mut transaction = pool.begin().await?;
    lock_workspace(&mut transaction, &actor.workspace_id).await?;
    let owners: Vec<&String> = services.iter().filter_map(|s| s.owner.as_ref()).collect();
    let unknown_teams = unknown_teams(&mut transaction, &actor.workspace_id, &owners).await?;
    for service in &mut services {
        service.owner = service.owner.take().filter(|t| !unknown_teams.contains(t));
    }
    let keys: Vec<&str> = services.iter().map(|s| s.key.as_str()).collect();
    let names: Vec<Option<&str>> = services.iter().map(|s| s.name.as_deref()).collect();
    let descriptions: Vec<Option<&str>> =
        services.iter().map(|s| s.description.as_deref()).collect();
    let owners: Vec<Option<&str>> = services.iter().map(|s| s.owner.as_deref()).collect();

    sqlx::query(
        "INSERT INTO services (workspace_id, key, by_hand)
         SELECT $1, key, false FROM unnest($2::text[]) AS key
         ON CONFLICT (workspace_id, key) DO NOTHING",
    )
    .bind(&actor.workspace_id)
    .bind(&keys)
    .execute(&mut *transaction)
    .await?;
    let missing: Vec<String> = sqlx::query_scalar(
        "UPDATE service_sources SET missing = true
         WHERE workspace_id = $1 AND source = $2 AND NOT missing AND service <> ALL($3)
         RETURNING service",
    )
    .bind(&actor.workspace_id)
    .bind(&source)
    .bind(&keys)
    .fetch_all(&mut *transaction)
    .await?;
    sqlx::query(
        "INSERT INTO service_sources
            (workspace_id, source, service, name, description, owner, seen_at)
         SELECT $1, $2, key, name, description, owner, now()
         FROM unnest($3::text[], $4::text[], $5::text[], $6::text[])
            AS item (key, name, description, owner)
         ON CONFLICT (workspace_id, source, service) DO UPDATE
         SET name = excluded.name, description = excluded.description, owner = excluded.owner,
             seen_at = excluded.seen_at, missing = false",
    )
    .bind(&actor.workspace_id)
    .bind(&source)
    .bind(&keys)
    .bind(&names)
    .bind(&descriptions)
    .bind(&owners)
    .execute(&mut *transaction)
    .await?;

    let (from, to): (Vec<&str>, Vec<&str>) = services
        .iter()
        .flat_map(|s| {
            s.depends_on
                .iter()
                .map(|needs| (s.key.as_str(), needs.as_str()))
        })
        .filter(|(service, needs)| service != needs)
        .unzip();
    sqlx::query("DELETE FROM dependencies WHERE workspace_id = $1 AND source = $2")
        .bind(&actor.workspace_id)
        .bind(&source)
        .execute(&mut *transaction)
        .await?;
    sqlx::query(
        "INSERT INTO dependencies (workspace_id, service, needs, known_from, source)
         SELECT DISTINCT $1, seen.service, seen.needs, 'traffic', $2
         FROM unnest($3::text[], $4::text[]) AS seen (service, needs)
         JOIN services ON services.workspace_id = $1 AND services.key = seen.needs",
    )
    .bind(&actor.workspace_id)
    .bind(&source)
    .bind(&from)
    .bind(&to)
    .execute(&mut *transaction)
    .await?;
    let unknown_services: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT needs FROM unnest($2::text[]) AS needs
         WHERE NOT EXISTS (SELECT 1 FROM services WHERE workspace_id = $1 AND key = needs)
         ORDER BY needs",
    )
    .bind(&actor.workspace_id)
    .bind(&to)
    .fetch_all(&mut *transaction)
    .await?;
    let result = json!({
        "synced": services.len(),
        "missing": missing,
        "unknown_teams": unknown_teams,
        "unknown_services": unknown_services,
    });
    audit::record(
        &mut transaction,
        &actor,
        "source.synced",
        &source,
        result.clone(),
    )
    .await?;
    transaction.commit().await?;
    Ok(Json(result))
}

async fn read(
    connection: &mut PgConnection,
    workspace_id: &str,
    key: &str,
) -> Result<Option<(Service, i32)>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct Row {
        #[sqlx(flatten)]
        service: Service,
        version: i32,
    }
    let row: Option<Row> =
        sqlx::query_as("SELECT * FROM service_view WHERE workspace_id = $1 AND key = $2")
            .bind(workspace_id)
            .bind(key)
            .fetch_optional(connection)
            .await?;
    Ok(row.map(|row| (row.service, row.version)))
}

/// Empty fields for a service that does not exist.
async fn set_by_hand(
    connection: &mut PgConnection,
    workspace_id: &str,
    key: &str,
) -> Result<NewService, sqlx::Error> {
    let set: Option<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT name, description, owner FROM services WHERE workspace_id = $1 AND key = $2",
    )
    .bind(workspace_id)
    .bind(key)
    .fetch_optional(connection)
    .await?;
    Ok(
        set.map_or_else(NewService::default, |(name, description, owner)| {
            NewService {
                name,
                description,
                owner,
            }
        }),
    )
}

async fn unknown_teams(
    connection: &mut PgConnection,
    workspace_id: &str,
    keys: &[&String],
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT asked FROM unnest($2::text[]) AS asked
         WHERE NOT EXISTS (SELECT 1 FROM teams WHERE workspace_id = $1 AND key = asked)
         ORDER BY asked",
    )
    .bind(workspace_id)
    .bind(keys)
    .fetch_all(connection)
    .await
}

/// One change at a time per workspace, so that a sync and a person cannot collide.
async fn lock_workspace(
    connection: &mut PgConnection,
    workspace_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT 1 FROM workspaces WHERE id = $1 FOR NO KEY UPDATE")
        .bind(workspace_id)
        .execute(connection)
        .await?;
    Ok(())
}

pub fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no service {key}"),
        "Find it with GET /v1/services, or create it with PUT /v1/services/{key}",
    )
}
