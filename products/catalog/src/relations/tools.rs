//! The tool for what breaks when an item does.

use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{
    domain::Direction,
    http::{Reach, impact_of_item},
};
use crate::tools::text;

pub fn what_breaks_if() -> Tool {
    Tool {
        name: "what_breaks_if",
        description: "What is affected if this service or other item goes down? \
                      depth 1 uses it directly.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "item": text("The key, for example checkout-api or cluster-1"),
                "depth": { "type": "integer", "minimum": 1, "maximum": 20, "default": 3 },
            },
            "required": ["item"],
        }),
        read_only: true,
    }
}

#[derive(Deserialize)]
struct WhatBreaks {
    /// `service` is the name it had when there were only services.
    #[serde(alias = "service")]
    item: String,
    depth: Option<u32>,
}

pub async fn impact(pool: &PgPool, actor: &Actor, arguments: Value) -> Result<Value, ApiError> {
    let WhatBreaks { item, depth } = parse(arguments)?;
    let reach = Reach {
        direction: Direction::Up,
        depth,
    };
    impact_of_item(pool, actor, &item, reach).await
}
