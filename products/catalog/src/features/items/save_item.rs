//! Adds or changes an item: `PUT /v1/items/{key}` and the tool `register_item`.
//!
//! Saving a service is saving an item of kind `service`, so `/v1/services` calls [`save`].

use crate::{
    domain::item::{Description, Kind, Lifecycle, Properties, check_kind, parse_name},
    shared::lock_organisation,
};
use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    domain::{Key, Name},
    error::ApiError,
    http::{Body, check_version, etag},
    mcp::{Tool, parse},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, PgPool};

/// The fields a person sets. An empty one is filled in by a source, if any.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewItem {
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

/// Fields that are kept when they are left out.
#[derive(Deserialize)]
struct Fields {
    workspace: Option<String>,
    name: Option<String>,
    description: Option<String>,
    owner: Option<String>,
}

impl Fields {
    fn change(self, set: &mut SetByHand) -> Result<(), ApiError> {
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

/// The fields a person sets, as they are saved.
#[derive(Debug, Default, Serialize, sqlx::FromRow)]
pub(crate) struct SetByHand {
    /// What was asked. It is looked up, and is empty when it is read back: leaving it out
    /// keeps the item where it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[sqlx(skip)]
    pub workspace: Option<String>,
    pub name: Option<Name>,
    pub description: Option<Description>,
    /// The key of a team.
    pub owner: Option<Key>,
    pub kind: Option<Kind>,
    pub properties: Properties,
    pub lifecycle: Lifecycle,
}

/// What people and sources say together.
#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct Item {
    pub key: Key,
    /// The key of its workspace.
    pub workspace: String,
    pub name: String,
    pub description: Option<String>,
    pub owner: Option<Key>,
    kind: Kind,
    properties: Value,
    lifecycle: Lifecycle,
    /// Every source that knew this item stopped seeing it.
    pub missing: bool,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    headers: HeaderMap,
    Body(new): Body<NewItem>,
) -> Result<impl IntoResponse, ApiError> {
    let (item, version) = save(&pool, &actor, &key, &headers, None, |_| new.parse()).await?;
    Ok((etag(version), Json(item)))
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "register_item",
        description: "Add an item of any kind or update it. Fields you leave out stay \
                      the same, and so do properties you do not name.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": text(
                    "The key of a workspace. Needed for something new when there is more than one.",
                ),
                "key": text("Lowercase, for example cluster-1"),
                "name": text("For people"),
                "description": text("What it does"),
                "owner": text("The key of a team, for a new item"),
                "kind": { "type": "string", "enum": Kind::ALL },
                "properties": {
                    "type": "object",
                    "description": "Text, numbers or true and false",
                    "additionalProperties": { "type": ["string", "number", "boolean"] },
                },
                "lifecycle": { "type": "string", "enum": Lifecycle::ALL },
            },
            "required": ["key"],
        }),
        read_only: false,
    }
}

#[derive(Deserialize)]
struct Register {
    key: String,
    #[serde(flatten)]
    fields: Fields,
    kind: Option<String>,
    #[serde(default)]
    properties: Map<String, Value>,
    lifecycle: Option<String>,
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let new: Register = parse(arguments)?;
    let headers = HeaderMap::new();
    let (item, _) = save(pool, actor, &new.key, &headers, None, |mut set| {
        if let Some(lifecycle) = &new.lifecycle {
            set.lifecycle = Lifecycle::parse(lifecycle)?;
        }
        if let Some(kind) = &new.kind {
            set.kind = Some(Kind::parse(kind)?);
        }
        set.properties = set.properties.with(new.properties)?;
        new.fields.change(&mut set)?;
        Ok(set)
    })
    .await?;
    Ok(mark_outside(item))
}

/// `change` gets what people set before and returns what must be saved. It runs after
/// the checks on the item that is there. With `only` the item must be of that kind, when
/// it exists.
pub(crate) async fn save(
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
    lock_organisation(&mut transaction, organisation).await?;
    let at = workspace_of(&mut transaction, organisation, key.as_str()).await?;
    let current = match &at {
        // A key that something hidden has can only be said to be taken.
        Some(at) if !actor.may_read(Some(at)) => return Err(taken(key.as_str())),
        Some(at) => Some(actor.changeable_workspace(Some(at))?),
        None => None,
    };
    let before = kind_and_version(&mut transaction, actor, key.as_str()).await?;
    if let (Some(only), Some((kind, _))) = (only, before) {
        check_kind(&key, kind, only)?;
    }
    check_version(headers, before.map(|(_, version)| version))?;
    let set = set_by_hand(&mut transaction, organisation, key.as_str()).await?;
    let new = change(set)?;
    if let Some(owner) = &new.owner
        && !team_exists(&mut transaction, organisation, owner).await?
    {
        return Err(no_team(owner.as_str()));
    }
    let asked = new.workspace.as_deref();
    if let Some(at) = &at {
        workspaces::check_same(&mut transaction, actor, at, asked).await?;
    }
    let workspace = match current {
        Some(current) => current,
        None => {
            let new = workspaces::for_new(&mut transaction, actor, asked).await?;
            actor.changeable_workspace(Some(&new.id))?
        }
    };
    upsert(&mut transaction, organisation, &workspace, &key, &new).await?;
    let (item, version) = read(&mut transaction, actor, key.as_str())
        .await?
        .ok_or_else(|| unknown(key.as_str()))?;
    let action = format!("{what}.saved");
    audit::record(&mut transaction, actor, &action, key.as_str(), json!(new)).await?;
    transaction.commit().await?;
    Ok((item, version))
}

/// The id of its workspace, also of an item that the caller may not see.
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

/// Of an item that the actor can see.
async fn kind_and_version(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<(Kind, i32)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT kind, version FROM item_view WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await
}

/// The item and its version, when there is one that the actor can see.
async fn read(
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
        "SELECT key, workspace, name, description, owner, kind, properties, lifecycle, missing,
                version
         FROM item_view WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| (row.item, row.version)))
}

/// Empty fields for an item that does not exist.
async fn set_by_hand(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<SetByHand, sqlx::Error> {
    let row = sqlx::query_as(
        "SELECT name, description, owner, kind, properties, lifecycle FROM items
         WHERE organisation_id = $1 AND key = $2",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_optional(connection)
    .await?;
    Ok(row.unwrap_or_default())
}

async fn team_exists(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &Key,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM teams WHERE organisation_id = $1 AND key = $2)",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_one(connection)
    .await
}

/// Adds the item to this workspace, or changes it. One that exists stays where it is.
async fn upsert(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace: &ChangeableWorkspace,
    key: &Key,
    set: &SetByHand,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO items AS i
            (organisation_id, key, by_hand, name, description, owner, kind, properties, lifecycle,
             workspace_id)
         VALUES ($1, $2, true, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (organisation_id, key) DO UPDATE
         SET by_hand = true, name = excluded.name, description = excluded.description,
             owner = excluded.owner, kind = excluded.kind, properties = excluded.properties,
             lifecycle = excluded.lifecycle, version = i.version + 1",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(&set.name)
    .bind(&set.description)
    .bind(&set.owner)
    .bind(set.kind)
    .bind(&set.properties)
    .bind(set.lifecycle)
    .bind(workspace.id())
    .execute(connection)
    .await?;
    Ok(())
}

fn no_team(key: &str) -> ApiError {
    ApiError::invalid(
        format!("There is no team {key}"),
        "Create it first with PUT /v1/teams/{key}",
    )
}

fn taken(key: &str) -> ApiError {
    ApiError::conflict(
        "key_taken",
        format!("The key {key} is taken"),
        "Choose another key",
    )
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items, or create it with PUT /v1/items/{key}",
    )
}

/// A source may have written the name, the description and the properties.
fn mark_outside(item: Item) -> Value {
    json!({
        "key": item.key,
        "workspace": item.workspace,
        "kind": item.kind,
        "owner": item.owner,
        "lifecycle": item.lifecycle,
        "missing": item.missing,
        "outside_content": {
            "name": item.name,
            "description": item.description,
            "properties": item.properties,
        },
    })
}

/// An argument that is text.
fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
