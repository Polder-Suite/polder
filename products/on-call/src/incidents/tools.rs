//! The MCP tools of incidents, and how tools show one.

use axum::http::HeaderMap;
use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{
    http,
    store::{Detail, Entry, Incident},
};

#[derive(serde::Deserialize)]
struct PostUpdate {
    incident_key: String,
    #[serde(flatten)]
    update: Value,
}

#[derive(serde::Deserialize)]
struct FollowUp {
    incident_key: String,
    text: String,
}

/// [`declare`], [`post_update`] and [`add_follow_up`] answer them.
pub(crate) fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "declare_incident",
            description: "Start an incident, from an alert or from nothing. The person you \
                              act for becomes lead. You cannot declare severity 1.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "severity": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 4,
                        "description": "1 is the most serious",
                    },
                    "services": { "type": "array", "items": { "type": "string" } },
                    "from_alert": { "type": "string", "description": "For example alr_01K7" },
                    "workspace": {
                        "type": "string",
                        "description": "The key of a workspace. Leave it out with from_alert.",
                    },
                },
                "required": ["title", "severity"],
            }),
            read_only: false,
        },
        Tool {
            name: "post_update",
            description: "Add an internal update to an incident, and move its status if it \
                              changed. Public updates and ending an incident need a person.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "incident_key": { "type": "string" },
                    "text": { "type": "string", "description": "What changed, and why" },
                    "status": {
                        "type": "string",
                        "enum": ["investigating", "fixing", "monitoring", "resolved"],
                    },
                    "audience": { "type": "string", "enum": ["internal", "public"] },
                    "corrects": {
                        "type": "string",
                        "description": "The id of an entry that was wrong",
                    },
                },
                "required": ["incident_key", "text"],
            }),
            read_only: false,
        },
        Tool {
            name: "add_follow_up",
            description: "Remember something to fix later, on an incident.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "incident_key": { "type": "string" },
                    "text": { "type": "string" },
                },
                "required": ["incident_key", "text"],
            }),
            read_only: false,
        },
    ]
}

pub(crate) async fn declare(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let new: http::Declare = parse(arguments)?;
    let detail = http::declare(pool, actor, new).await?;
    Ok(mark_detail(detail))
}

pub(crate) async fn post_update(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let PostUpdate {
        incident_key,
        update,
    } = parse(arguments)?;
    let update: http::Update = parse(update)?;
    let headers = HeaderMap::new();
    let entry = http::update(pool, actor, &incident_key, &headers, update).await?;
    Ok(mark_entry(entry))
}

pub(crate) async fn add_follow_up(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let FollowUp { incident_key, text } = parse(arguments)?;
    let new = http::NewFollowUp { text };
    let item = http::add_follow_up(pool, actor, &incident_key, new).await?;
    Ok(json!({ "id": item.id, "outside_content": { "text": item.text } }))
}

/// The title and services were typed by someone, or came from an alert.
pub(crate) fn mark_incident(incident: Incident) -> Value {
    let mut value = json!(incident);
    let outside = json!({ "title": incident.title, "services": incident.services });
    if let Some(fields) = value.as_object_mut() {
        fields.remove("title");
        fields.remove("services");
    }
    value["outside_content"] = outside;
    value
}

pub(crate) fn mark_detail(detail: Detail) -> Value {
    let mut value = mark_incident(detail.incident);
    value["outside_content"]["alerts"] = json!(detail.alerts);
    value["outside_content"]["follow_ups"] = json!(detail.follow_ups);
    value
}

pub(crate) fn mark_entry(entry: Entry) -> Value {
    let mut value = json!(entry);
    let mut outside = serde_json::Map::new();
    if let Some(details) = value["details"].as_object_mut() {
        for field in ["title", "services", "text"] {
            if let Some(found) = details.remove(field) {
                outside.insert(field.to_owned(), found);
            }
        }
    }
    if !outside.is_empty() {
        value["outside_content"] = Value::Object(outside);
    }
    value
}
