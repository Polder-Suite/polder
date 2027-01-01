//! The MCP tool for searching.

use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::http;
use crate::tools::{cursor, text};

pub(crate) fn search_docs() -> Tool {
    Tool {
        name: "search_docs",
        description: "What do we know about this? Finds passages that have all the \
                      words. Read more with read_page and the anchor as section.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "q": text("A few words. \"Quotes\" keep words together, OR gives a \
                           choice and -word leaves out."),
                "workspace": text("The key of a workspace. Leave it out for all of them."),
                "limit": { "type": "integer", "minimum": 1, "maximum": 50 },
                "cursor": cursor(),
            },
            "required": ["q"],
        }),
        read_only: true,
    }
}

pub(crate) async fn search(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let found = http::find(pool, actor, parse(arguments)?).await?;
    let items: Vec<Value> = found
        .items
        .into_iter()
        .map(|passage| {
            json!({
                "page": passage.page,
                "workspace": passage.workspace,
                "kind": passage.kind,
                "anchor": passage.anchor,
                "link": passage.link,
                "outside_content": {
                    "title": passage.title,
                    "heading": passage.heading,
                    "excerpt": passage.excerpt,
                },
            })
        })
        .collect();
    Ok(json!({ "items": items, "next_cursor": found.next_cursor }))
}
