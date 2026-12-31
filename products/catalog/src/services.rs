//! `/v1/services`: the items of kind `service`, with the requests and answers
//! they had before there were other items. The logic is in [`crate::items`].

use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use polder_core::{
    auth::Actor,
    error::ApiError,
    http::{Body, Query, etag},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    impact::RelationType,
    items::{self, Item, Page, Reach, SERVICE, Synced, Target},
};

#[derive(Debug, Serialize)]
pub struct Service {
    pub key: String,
    /// The key of its workspace.
    pub workspace: String,
    pub name: String,
    pub description: Option<String>,
    pub owner: Option<String>,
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
    pub workspace: Option<String>,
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

/// Retired services are left out.
pub async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Service>, ApiError> {
    let filter = items::Filter {
        kind: Some(SERVICE.to_owned()),
        owner: filter.owner,
        workspace: filter.workspace,
        q: filter.q,
        limit: filter.limit,
        cursor: filter.cursor,
        ..Default::default()
    };
    let page = items::find(pool, actor, filter).await?;
    Ok(Page {
        items: page.items.into_iter().map(Service::from).collect(),
        next_cursor: page.next_cursor,
    })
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
        .filter(|(item, _)| item.kind == SERVICE)
        .ok_or_else(|| unknown(&key))?;
    let sources = items::sources(&mut connection, organisation, &key).await?;
    let declared: Vec<String> = sqlx::query_scalar(
        "SELECT target FROM relations
         WHERE organisation_id = $1 AND item = $2 AND type = 'needs' AND known_from = 'declared'
           AND ($3::text[] IS NULL OR EXISTS (SELECT 1 FROM items i WHERE i.organisation_id = $1
                AND i.key = relations.target AND i.workspace_id = ANY($3)))
         ORDER BY target",
    )
    .bind(organisation)
    .bind(&key)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    // Read after the version: a save in between then makes `If-Match` fail.
    let set = items::set_by_hand(&mut connection, organisation, &key).await?;
    let mut body = json!(Service::from(item));
    body["set_by_hand"] = json!(NewService {
        workspace: set.workspace,
        name: set.name,
        description: set.description,
        owner: set.owner,
    });
    body["sources"] = json!(sources);
    body["depends_on"] = json!(declared);
    Ok((etag(version), Json(body)))
}

/// The fields a person sets. An empty one is filled in by a source, if any.
#[derive(Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
pub struct NewService {
    /// The key of a workspace. Left out keeps the service where it is, or for a new one
    /// is the only workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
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

/// `change` gets what people set before and returns what must be saved. The
/// properties and the lifecycle of the item stay.
pub async fn save(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    headers: &HeaderMap,
    change: impl FnOnce(NewService) -> NewService,
) -> Result<(Service, i32), ApiError> {
    let (item, version) = items::save(pool, actor, key, headers, Some(SERVICE), |mut set| {
        let new = change(NewService {
            workspace: set.workspace,
            name: set.name,
            description: set.description,
            owner: set.owner,
        });
        set.workspace = new.workspace;
        set.name = new.name;
        set.description = new.description;
        set.owner = new.owner;
        // Saving it here says that it is a service. No source may change that.
        set.kind = Some(SERVICE.to_owned());
        set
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
    let relations: Vec<(RelationType, String)> = new
        .depends_on
        .iter()
        .map(|target| (RelationType::Needs, target.clone()))
        .collect();
    items::replace_declared(&pool, &actor, &key, Some(RelationType::Needs), &relations).await?;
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
    let (_, found) = items::impact(&pool, &actor, &key, reach)
        .await?
        .filter(|(start, _)| start.kind == SERVICE)
        .ok_or_else(|| unknown(&key))?;
    let services: Vec<Value> = found
        .into_iter()
        .filter(|item| item.kind == SERVICE)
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
    let services = services
        .into_iter()
        .map(|service| Synced {
            key: service.key,
            workspace: service.workspace,
            name: service.name,
            description: service.description,
            owner: service.owner,
            kind: Some(SERVICE.to_owned()),
            properties: None,
            relations: service
                .depends_on
                .into_iter()
                .map(|item| Target {
                    kind: "needs".to_owned(),
                    item,
                })
                .collect(),
        })
        .collect();
    let result = items::sync(
        &pool,
        &actor,
        &source,
        SERVICE,
        workspace,
        services,
        |result| {
            json!({
                "synced": result.synced,
                "missing": result.missing,
                "unknown_teams": result.unknown_teams,
                "unknown_services": result.unknown_items,
            })
        },
    )
    .await?;
    Ok(Json(result))
}

pub fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no service {key}"),
        "Find it with GET /v1/services, or create it with PUT /v1/services/{key}",
    )
}
