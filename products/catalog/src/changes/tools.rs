//! The tool for changes.

use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{http, store::Change};
use crate::tools::{in_workspace, text};

pub fn recent_changes() -> Tool {
    let time = json!({ "type": "string", "format": "date-time" });
    Tool {
        name: "recent_changes",
        description: "What went live around this time? Newest first.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": in_workspace(),
                "since": time,
                "until": time,
                "service": text("Leave it out for all services"),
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

/// Another system may have written the text.
fn mark_outside(change: Change) -> Value {
    json!({
        "id": change.id,
        "service": change.service,
        "workspace": change.workspace,
        "at": change.at,
        "outside_content": {
            "title": change.title,
            "version": change.version,
            "url": change.url,
        },
    })
}
