//! The tools for services.

use axum::http::HeaderMap;
use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::http::{self, Service};
use crate::{
    items::Fields,
    tools::{in_workspace, new_in_workspace, text},
};

pub fn find_service() -> Tool {
    Tool {
        name: "find_service",
        description: "Which service is this, and who owns it?",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": in_workspace(),
                "q": text("Part of the key, name or description"),
                "owner": text("The key of a team"),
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

pub fn register_service() -> Tool {
    Tool {
        name: "register_service",
        description: "Add a service or update it. Fields you leave out stay the same. \
                      Giving a service to another team is not possible.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": new_in_workspace(),
                "key": text("Lowercase, for example checkout-api"),
                "name": text("For people"),
                "description": text("What it does"),
                "owner": text("The key of a team, for a new service"),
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
}

pub async fn register(pool: &PgPool, actor: &Actor, arguments: Value) -> Result<Value, ApiError> {
    let Register { key, fields } = parse(arguments)?;
    let headers = HeaderMap::new();
    let (service, _) = http::save(pool, actor, &key, &headers, fields, |before| before).await?;
    Ok(mark_outside(service))
}

/// A source may have written the name and the description.
fn mark_outside(service: Service) -> Value {
    json!({
        "key": service.key,
        "workspace": service.workspace,
        "owner": service.owner,
        "missing": service.missing,
        "outside_content": { "name": service.name, "description": service.description },
    })
}
