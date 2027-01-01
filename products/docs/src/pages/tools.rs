//! The MCP tools for pages and runbooks.

use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{
    actions,
    http::{self, RunbookQuery},
    store::{self, Summary},
};
use crate::{
    search::passages,
    tools::{cursor, text},
};

pub(crate) fn read_page() -> Tool {
    Tool {
        name: "read_page",
        description: "Read a page as Markdown, or one section with everything under it",
        input_schema: json!({
            "type": "object",
            "properties": {
                "page": text("The id of a page, such as pag_01K7"),
                "section": text("An anchor from search_docs or from the sections of the \
                                 page. Leave it out for the whole page."),
            },
            "required": ["page"],
        }),
        read_only: true,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    page: String,
    section: Option<String>,
}

pub(crate) async fn read(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let asked: Read = parse(arguments)?;
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let page = store::read(&mut connection, actor, &asked.page).await?;
    let passages = passages::split(page.body.as_str());
    let mut answer = summary(&page.summary);
    let body = match &asked.section {
        None => {
            answer["outside_content"]["sections"] = json!(http::sections(&passages));
            page.body.as_str()
        }
        Some(anchor) => {
            answer["section"] = json!(anchor);
            passages::section(page.body.as_str(), &passages, anchor).ok_or_else(|| {
                ApiError::not_found(
                    format!("The page {} has no section {anchor}", asked.page),
                    "Read the page without section. Its sections have the anchors.",
                )
            })?
        }
    };
    answer["outside_content"]["body"] = json!(body);
    Ok(answer)
}

pub(crate) fn find_runbook() -> Tool {
    Tool {
        name: "find_runbook",
        description: "What should I do when this service breaks? Read what it finds \
                      with read_page.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "service": text("The key of a service, for example checkout-api"),
                "workspace": text("The key of a workspace. Leave it out for all of \
                                   them."),
                "cursor": cursor(),
            },
            "required": ["service"],
        }),
        read_only: true,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FindRunbook {
    service: String,
    workspace: Option<String>,
    cursor: Option<String>,
}

pub(crate) async fn runbooks(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let asked: FindRunbook = parse(arguments)?;
    let query = RunbookQuery {
        service: asked.service,
        workspace: asked.workspace,
        limit: None,
        cursor: asked.cursor,
    };
    let found = http::find_runbooks(pool, actor, query).await?;
    let items: Vec<Value> = found.items.iter().map(summary).collect();
    Ok(json!({ "items": items, "next_cursor": found.next_cursor }))
}

pub(crate) fn write_page() -> Tool {
    Tool {
        name: "write_page",
        description: "Create a new page. Use search_docs first: when there is one \
                      already, use suggest_edit on it.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": text("The key of a workspace. Needed without a parent when \n                                           there is more than one."),
                "title": text("At most 200 characters"),
                "emoji": text("One emoji shown in front of the title"),
                "body": text("Markdown, without the title"),
                "collection": text("The id of a collection, from list_collections. \
                                    Needed without a parent when the workspace has \
                                    more than one."),
                "parent": text("The id of the page it goes under, in the same collection"),
                "position": { "type": "integer", "minimum": 0,
                    "description": "Its place under the parent. Left out is last." },
                "kind": { "type": "string", "enum": ["page", "runbook"] },
                "services": { "type": "array", "items": { "type": "string" },
                    "description": "Keys of the services it is about" },
                "note": text("Why you made it, at most 500 characters"),
            },
            "required": ["title"],
        }),
        read_only: false,
    }
}

pub(crate) async fn write(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let page = actions::create(pool, actor, parse(arguments)?).await?;
    Ok(summary(&page.summary))
}

/// Everything but the text. What someone typed is marked.
fn summary(page: &Summary) -> Value {
    json!({
        "page": page.id,
        "workspace": page.workspace,
        "collection": page.collection,
        "parent": page.parent,
        "kind": page.kind,
        "services": page.services,
        "revision": page.revision,
        "updated_by": page.updated_by,
        "updated_actor": page.updated_actor,
        "updated_at": page.updated_at,
        "archived_at": page.archived_at,
        "link": page.link,
        "outside_content": { "title": page.title, "emoji": page.emoji },
    })
}
