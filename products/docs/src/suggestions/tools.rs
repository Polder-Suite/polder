//! The MCP tool for suggestions.

use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::http;
use crate::{shared::not_null, tools::text};

pub(crate) fn suggest_edit() -> Tool {
    Tool {
        name: "suggest_edit",
        description: "Propose a change to an existing page. A person accepts or \
                      rejects it. The page does not change before that.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "page": text("The id of a page, such as pag_01K7"),
                "edits": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 50,
                    "description": "Applied in order, all or none",
                    "items": {
                        "type": "object",
                        "properties": {
                            "find": text("Text exactly as in the Markdown of the page. \
                                          It must occur once."),
                            "replace": text("What comes in its place"),
                        },
                        "required": ["find", "replace"],
                    },
                },
                "note": text("Why, for the person who decides. At most 500 characters."),
                "revision": { "type": "integer",
                    "description": "The revision you read. Left out is the current one." },
            },
            "required": ["page", "edits"],
        }),
        read_only: false,
    }
}

pub(crate) async fn suggest(
    pool: &PgPool,
    actor: &Actor,
    mut arguments: Value,
) -> Result<Value, ApiError> {
    let page = arguments
        .as_object_mut()
        .and_then(|fields| fields.remove("page"))
        .and_then(|page| page.as_str().map(str::to_owned));
    let page = not_null("page", page)?;
    let made = http::create(pool, actor, &page, parse(arguments)?).await?;
    let suggestion = made.suggestion;
    Ok(json!({
        "id": suggestion.id,
        "page": suggestion.page,
        "revision": suggestion.revision,
        "state": suggestion.state,
        "applies": made.applies,
        "outside_content": { "page_title": suggestion.page_title },
    }))
}
