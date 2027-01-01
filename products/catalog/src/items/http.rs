//! The routes for items, and what the tools and `/v1/services` do in the same way.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
};
use polder_core::{
    audit,
    auth::{Actor, ActorKind},
    domain::Key,
    error::ApiError,
    http::{Body, Query, check_version, etag},
    workspaces,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::PgPool;

use super::{
    domain::{
        Description, Item, Kind, Lifecycle, Properties, PropertyFilter, SetByHand,
        check_agent_change, check_kind, parse_name,
    },
    store::{self, Wanted},
};
use crate::{
    page::{self, Page},
    relations, sources, teams,
};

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
    let kind = filter.kind.as_deref().map(Kind::parse).transpose()?;
    let lifecycle = filter.lifecycle.as_deref().map(Lifecycle::parse);
    let lifecycle = lifecycle.transpose()?;
    let property = filter.property.as_deref().map(PropertyFilter::parse);
    let property = property.transpose()?;
    let limit = page::limit(filter.limit);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let wanted = Wanted {
        workspace_id: workspaces::filter(&mut connection, actor, asked).await?,
        kind,
        owner: filter.owner,
        lifecycle,
        property,
        q: filter.q,
        cursor: filter.cursor,
    };
    let found = store::list(&mut connection, actor, &wanted, limit + 1).await?;
    Ok(Page::new(found, limit, |item| item.key.to_string()))
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("services:read")?;
    let mut connection = pool.acquire().await?;
    let organisation = &actor.organisation_id;
    let (item, version) = store::read(&mut connection, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    let sources = sources::seen_by(&mut connection, organisation, &key).await?;
    let outgoing = relations::outgoing(&mut connection, organisation, &key).await?;
    let incoming = relations::incoming(&mut connection, organisation, &key).await?;
    // Read after the version: a save in between then makes `If-Match` fail.
    let set = store::set_by_hand(&mut connection, organisation, &key).await?;
    let mut body = json!(item);
    body["set_by_hand"] = json!(set);
    body["sources"] = json!(sources);
    body["relations"] = json!(outgoing);
    body["incoming"] = json!(incoming);
    Ok((etag(version), Json(body)))
}

/// The fields a person sets. An empty one is filled in by a source, if any.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewItem {
    /// The key of a workspace. Left out keeps the item where it is, or for a new one
    /// is the only workspace.
    workspace: Option<String>,
    name: Option<String>,
    description: Option<String>,
    /// The key of a team.
    owner: Option<String>,
    kind: Option<String>,
    #[serde(default)]
    properties: Map<String, Value>,
    /// Only people set it. Left out means `live`.
    lifecycle: Option<String>,
}

impl NewItem {
    fn parse(self) -> Result<SetByHand, ApiError> {
        let lifecycle = self.lifecycle.as_deref().map(Lifecycle::parse);
        let mut set = SetByHand {
            lifecycle: lifecycle.transpose()?.unwrap_or_default(),
            kind: self.kind.as_deref().map(Kind::parse).transpose()?,
            properties: Properties::parse(self.properties)?,
            ..SetByHand::default()
        };
        let fields = Fields {
            workspace: self.workspace,
            name: self.name,
            description: self.description,
            owner: self.owner,
        };
        fields.change(&mut set)?;
        Ok(set)
    }
}

/// The fields that services and other items both have.
#[derive(Deserialize)]
pub struct Fields {
    pub workspace: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub owner: Option<String>,
}

impl Fields {
    /// What is left out stays as it is.
    pub fn change(self, set: &mut SetByHand) -> Result<(), ApiError> {
        if self.workspace.is_some() {
            set.workspace = self.workspace;
        }
        if self.name.is_some() {
            set.name = parse_name(self.name.as_deref())?;
        }
        if let Some(text) = self.description {
            set.description = Some(Description::parse("description", text)?);
        }
        if let Some(owner) = self.owner {
            // What cannot be a key is no team either.
            let key = Key::parse("team", &owner).map_err(|_| no_team(&owner))?;
            set.owner = Some(key);
        }
        Ok(())
    }
}

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewItem>,
) -> Result<impl IntoResponse, ApiError> {
    let (item, version) = save(&pool, &actor, &key, &headers, None, |_| new.parse()).await?;
    Ok((etag(version), Json(item)))
}

/// `change` gets what people set before and returns what must be saved. It runs after
/// the checks on the item that is there. With `only` the item must be of that kind, when
/// it exists.
pub async fn save(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    headers: &HeaderMap,
    only: Option<Kind>,
    change: impl FnOnce(SetByHand) -> Result<SetByHand, ApiError>,
) -> Result<(Item, i32), ApiError> {
    actor.require("services:write")?;
    let what = only.map_or("item", Kind::as_str);
    let key = Key::parse(what, key)?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    store::lock_organisation(&mut transaction, organisation).await?;
    let at = store::workspace_of(&mut transaction, organisation, key.as_str()).await?;
    let current = match &at {
        // A key that something hidden has can only be said to be taken.
        Some(at) if !actor.may_read(Some(at)) => return Err(taken(key.as_str())),
        Some(at) => Some(actor.changeable_workspace(Some(at))?),
        None => None,
    };
    let before = store::read(&mut transaction, actor, key.as_str()).await?;
    if let (Some(only), Some((before, _))) = (only, &before) {
        check_kind(before, only)?;
    }
    check_version(headers, before.as_ref().map(|(_, version)| *version))?;
    let set = store::set_by_hand(&mut transaction, organisation, key.as_str()).await?;
    let new = change(set)?;
    if let Some(owner) = &new.owner {
        let owner = owner.as_str();
        let missing = teams::unknown(&mut transaction, organisation, &[owner]).await?;
        if !missing.is_empty() {
            return Err(no_team(owner));
        }
    }
    let asked = new.workspace.as_deref();
    let moved_to = match (&at, asked) {
        (None, asked) => Some(workspaces::for_new(&mut transaction, actor, asked).await?),
        (Some(at), Some(asked)) => workspaces::move_to(&mut transaction, actor, at, asked).await?,
        (Some(_), None) => None,
    };
    let workspace = match (&moved_to, current) {
        (None, Some(current)) => current,
        (moved_to, _) => {
            let id = moved_to.as_ref().map(|workspace| workspace.id.as_str());
            actor.changeable_workspace(id)?
        }
    };
    store::save(&mut transaction, organisation, &workspace, &key, &new).await?;
    if at.is_some() && moved_to.is_some() {
        relations::leave_behind(&mut transaction, organisation, &workspace, &key).await?;
    }
    let (item, version) = store::read(&mut transaction, actor, key.as_str())
        .await?
        .ok_or_else(|| unknown(key.as_str()))?;
    if let (ActorKind::Agent, Some((before, _))) = (actor.kind, before) {
        // Dropping the transaction undoes the change.
        check_agent_change(&before, &item)?;
    }
    let action = format!("{what}.saved");
    audit::record(&mut transaction, actor, &action, key.as_str(), json!(new)).await?;
    transaction.commit().await?;
    Ok((item, version))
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
    store::lock_organisation(&mut transaction, organisation).await?;
    let (item, version) = store::read(&mut transaction, &actor, &key)
        .await?
        .ok_or_else(|| unknown(&key))?;
    let at = store::workspace_of(&mut transaction, organisation, &key).await?;
    let workspace = actor.changeable_workspace(at.as_deref())?;
    check_version(&headers, Some(version))?;
    if item.lifecycle != Lifecycle::Retired {
        return Err(ApiError::conflict(
            "not_retired",
            format!("{key} is not retired"),
            "Set its lifecycle to retired first with PUT /v1/items/{key}",
        ));
    }
    let seen_by: Vec<String> = sources::seen_by(&mut transaction, organisation, &key)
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
    store::delete(&mut transaction, organisation, &workspace, &item.key).await?;
    audit::record(&mut transaction, &actor, "item.deleted", &key, json!(item)).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

fn no_team(key: &str) -> ApiError {
    ApiError::invalid(
        format!("There is no team {key}"),
        "Create it first with PUT /v1/teams/{key}",
    )
}

pub fn taken(key: &str) -> ApiError {
    ApiError::conflict(
        "key_taken",
        format!("The key {key} is taken"),
        "Choose another key",
    )
}

pub fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items, or create it with PUT /v1/items/{key}",
    )
}
