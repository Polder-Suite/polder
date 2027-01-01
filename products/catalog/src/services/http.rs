//! The routes for services, and what the tools do in the same way.

use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use polder_core::{
    auth::Actor,
    domain::{Key, Name},
    error::ApiError,
    http::{Body, Query, etag},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    items::{self, Description, Fields, Item, Kind, SetByHand},
    page::Page,
    relations::{self, Reach, RelationType, Target},
    sources::{self, Synced},
};

#[derive(Debug, Serialize)]
pub struct Service {
    pub key: Key,
    /// The key of its workspace.
    pub workspace: String,
    pub name: String,
    pub description: Option<String>,
    pub owner: Option<Key>,
    /// Every source that knew this service stopped seeing it.
    pub missing: bool,
}

impl From<Item> for Service {
    fn from(item: Item) -> Self {
        Self {
            key: item.key,
            workspace: item.workspace,
            name: item.name,
            description: item.description,
            owner: item.owner,
            missing: item.missing,
        }
    }
}

#[derive(Deserialize, Default)]
pub struct Filter {
    /// The key of a workspace.
    workspace: Option<String>,
    owner: Option<String>,
    q: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Service>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

/// Retired services are left out.
pub async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Service>, ApiError> {
    let filter = items::Filter {
        kind: Some(Kind::Service.as_str().to_owned()),
        owner: filter.owner,
        workspace: filter.workspace,
        q: filter.q,
        limit: filter.limit,
        cursor: filter.cursor,
        ..Default::default()
    };
    let page = items::find(pool, actor, filter).await?;
    Ok(page.map(Service::from))
}

/// What people set of a service.
#[derive(Serialize)]
struct ServiceSetByHand {
    name: Option<Name>,
    description: Option<Description>,
    owner: Option<Key>,
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("services:read")?;
    let mut connection = pool.acquire().await?;
    let organisation = &actor.organisation_id;
    let (item, version) = items::read(&mut connection, &actor, &key)
        .await?
        .filter(|(item, _)| item.kind == Kind::Service)
        .ok_or_else(|| unknown(&key))?;
    let sources = sources::seen_by(&mut connection, organisation, &key).await?;
    let declared = relations::declared_needs(&mut connection, organisation, &key).await?;
    // Read after the version: a save in between then makes `If-Match` fail.
    let set = items::set_by_hand(&mut connection, organisation, &key).await?;
    let mut body = json!(Service::from(item));
    body["set_by_hand"] = json!(ServiceSetByHand {
        name: set.name,
        description: set.description,
        owner: set.owner,
    });
    body["sources"] = json!(sources);
    body["depends_on"] = json!(declared);
    Ok((etag(version), Json(body)))
}

/// The fields a person sets. An empty one is filled in by a source, if any.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewService {
    /// The key of a workspace. Left out keeps the service where it is, or for a new one
    /// is the only workspace.
    workspace: Option<String>,
    name: Option<String>,
    description: Option<String>,
    /// The key of a team.
    owner: Option<String>,
}

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewService>,
) -> Result<impl IntoResponse, ApiError> {
    let fields = Fields {
        workspace: new.workspace,
        name: new.name,
        description: new.description,
        owner: new.owner,
    };
    // What is left out is no longer set.
    let empty = |before| SetByHand {
        name: None,
        description: None,
        owner: None,
        ..before
    };
    let (service, version) = save(&pool, &actor, &key, &headers, fields, empty).await?;
    Ok((etag(version), Json(service)))
}

/// Puts `fields` over what `keep` leaves of what people set before. The properties and
/// the lifecycle of the item stay.
pub async fn save(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    headers: &HeaderMap,
    fields: Fields,
    keep: impl FnOnce(SetByHand) -> SetByHand,
) -> Result<(Service, i32), ApiError> {
    let only = Some(Kind::Service);
    let (item, version) = items::save(pool, actor, key, headers, only, |set| {
        let mut set = keep(set);
        // Saving it here says that it is a service. No source may change that.
        set.kind = only;
        fields.change(&mut set)?;
        Ok(set)
    })
    .await?;
    Ok((item.into(), version))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    depends_on: Vec<String>,
}

/// Replaces what people declared the service needs. Other relations and what
/// sources saw stay.
pub async fn put_dependencies(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(mut new): Body<Needs>,
) -> Result<Json<Needs>, ApiError> {
    new.depends_on.sort();
    new.depends_on.dedup();
    relations::replace_needs(&pool, &actor, &key, &new.depends_on).await?;
    Ok(Json(new))
}

/// The whole map is walked, and only the services in it are listed.
pub async fn get_impact(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(reach): Query<Reach>,
) -> Result<Json<Value>, ApiError> {
    let direction = reach.direction;
    let (_, found) = relations::impact(&pool, &actor, &key, reach)
        .await?
        .filter(|(start, _)| start.kind == Kind::Service)
        .ok_or_else(|| unknown(&key))?;
    let services: Vec<Value> = found
        .into_iter()
        .filter(|item| item.kind == Kind::Service)
        .map(|item| {
            json!({
                "key": item.key,
                "workspace": item.workspace,
                "depth": item.depth,
                "owner": item.owner,
                "known_from": item.known_from,
            })
        })
        .collect();
    Ok(Json(
        json!({ "service": key, "direction": direction, "items": services }),
    ))
}

#[derive(Deserialize)]
pub struct Sync {
    /// For new services. A service can name its own.
    workspace: Option<String>,
    services: Vec<SyncedService>,
}

/// Unknown fields are ignored, because machines often send more.
#[derive(Deserialize)]
struct SyncedService {
    key: String,
    /// Only used when the service is new.
    workspace: Option<String>,
    name: Option<String>,
    description: Option<String>,
    owner: Option<String>,
    /// Other services it was seen talking to.
    #[serde(default)]
    depends_on: Vec<String>,
}

impl From<SyncedService> for Synced {
    fn from(service: SyncedService) -> Self {
        let needs = |item| Target {
            kind: RelationType::Needs.as_str().to_owned(),
            item,
        };
        Self {
            key: service.key,
            workspace: service.workspace,
            name: service.name,
            description: service.description,
            owner: service.owner,
            kind: Some(Kind::Service.as_str().to_owned()),
            properties: None,
            relations: service.depends_on.into_iter().map(needs).collect(),
        }
    }
}

/// The same sync as for items, with every item a service. Both replace all that
/// the source knows, so a source uses one of the two.
pub async fn sync(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(source): Path<String>,
    Body(Sync {
        workspace,
        services,
    }): Body<Sync>,
) -> Result<Json<Value>, ApiError> {
    let services = services.into_iter().map(Synced::from).collect();
    let what = Kind::Service.as_str();
    let answer = |result: sources::SyncResult| {
        json!({
            "synced": result.synced,
            "missing": result.missing,
            "unknown_teams": result.unknown_teams,
            "unknown_services": result.unknown_items,
        })
    };
    sources::sync(&pool, &actor, &source, what, workspace, services, answer)
        .await
        .map(Json)
}

pub fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no service {key}"),
        "Find it with GET /v1/services, or create it with PUT /v1/services/{key}",
    )
}
