//! The MCP tool for collections.

use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::http;
use crate::tools::text;

pub(crate) fn list_collections() -> Tool {
    Tool {
        name: "list_collections",
        description: "Which collections of pages are there? Their ids are what the \
                      argument collection of other tools takes.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": text("The key of a workspace. Leave it out for all of them."),
            },
        }),
        read_only: true,
    }
}

pub(crate) async fn list(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let found = http::find_all(pool, actor, parse(arguments)?).await?;
    let items: Vec<Value> = found
        .into_iter()
        .map(|collection| {
            json!({
                "collection": collection.id,
                "workspace": collection.workspace,
                // Someone typed the name.
                "outside_content": { "name": collection.name },
            })
        })
        .collect();
    Ok(json!({ "items": items }))
}
