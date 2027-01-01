//! The tools for items.

use axum::http::HeaderMap;
use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::PgPool;

use super::{
    domain::{Item, Kind, Lifecycle},
    http::{self, Fields},
};
use crate::tools::{in_workspace, new_in_workspace, text};

pub fn find_item() -> Tool {
    Tool {
        name: "find_item",
        description: "Which server, database, domain or other item is this, and who \
                      owns it?",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": in_workspace(),
                "q": text("Part of the key, name or description"),
                "kind": { "type": "string", "enum": Kind::ALL },
                "owner": text("The key of a team"),
                "lifecycle": {
                    "type": "string",
                    "enum": Lifecycle::ALL,
                    "description": "Retired items are left out without it",
                },
                "property": text("name:value, for example environment:production"),
                "cursor": text("next_cursor of the last answer"),
            },
        }),
        read_only: true,
    }
}

pub async fn find(pool: &PgPool, actor: &Actor, arguments: Value) -> Result<Value, ApiError> {
    let page = http::find(pool, actor, parse(arguments)?).await?;
    Ok(json!(page.map(mark_outside)))
}

pub fn register_item() -> Tool {
    Tool {
        name: "register_item",
        description: "Add an item of any kind or update it. Fields you leave out stay \
                      the same, and so do properties you do not name. You cannot give \
                      an item to another team, change its kind, retire it or bring it \
                      back.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": new_in_workspace(),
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

pub async fn register(pool: &PgPool, actor: &Actor, arguments: Value) -> Result<Value, ApiError> {
    let new: Register = parse(arguments)?;
    let headers = HeaderMap::new();
    let (item, _) = http::save(pool, actor, &new.key, &headers, None, |mut set| {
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
