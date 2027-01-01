//! The MCP tools for items. They use the same functions and permissions as the API.

use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
    people::check_people,
    workspaces,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::PgPool;

use super::{
    actions::{self, Changes},
    domain::Move,
    next,
    store::{self, Item, read},
};
use crate::{
    comments, history,
    shared::{begin_change, take},
};

/// The most comments and history entries `get_work` returns.
const RECENT: i64 = 50;

pub(crate) fn list() -> Vec<Tool> {
    let text = |description: &str| json!({ "type": "string", "description": description });
    let choice = |values: &[&str]| json!({ "type": "string", "enum": values });
    let kind = choice(&["task", "bug", "story"]);
    let priority = choice(&["urgent", "high", "medium", "low"]);
    let workspace = text("The key of a workspace. Leave it out for all of them.");
    let services = json!({ "type": "array", "items": { "type": "string" },
        "description": "Keys of services, such as checkout-api" });
    vec![
        Tool {
            name: "find_work",
            description: "Is there already an item for this? Newest first.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "q": text("Part of the title or key"),
                    "workspace": workspace,
                    "project": text("For example PAY"),
                    "status_group": choice(&["todo", "doing", "done"]),
                    "assignee": text("The key of a person, me or none"),
                    "type": kind,
                    "priority": priority,
                    "service": text("For example checkout-api"),
                    "cursor": text("next_cursor of the last answer"),
                },
            }),
            read_only: true,
        },
        Tool {
            name: "get_work",
            description: "What is the full story? One item with its latest comments and history.",
            input_schema: json!({
                "type": "object",
                "properties": { "key": text("For example PAY-151") },
                "required": ["key"],
            }),
            read_only: true,
        },
        Tool {
            name: "what_is_next",
            description: "What should be picked up now? Their own started items first, then \
                          their to do by priority, then unassigned items in the active cycle.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "person": text("The key of a person. Left out is who you act for."),
                    "project": text("Leave it out for all projects"),
                    "workspace": workspace,
                },
            }),
            read_only: true,
        },
        Tool {
            name: "create_work",
            description: "Add an item. looks_like lists open items that may be the same: \
                          check them before adding more.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project": text("For example PAY"),
                    "title": text("Short, at most 200 characters"),
                    "description": text("Markdown"),
                    "type": kind,
                    "priority": priority,
                    "assignee": text("The key of a person, or me"),
                    "services": services,
                    "cycle": text("The id of a cycle"),
                    "status": text("Name or id of a status"),
                },
                "required": ["project", "title"],
            }),
            read_only: false,
        },
        Tool {
            name: "update_work",
            description: "Change, move or comment on an item. All of it happens, or nothing. \
                          Only what you send changes; null clears.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "key": text("For example PAY-151"),
                    "title": text("Short, at most 200 characters"),
                    "description": text("Markdown"),
                    "type": kind,
                    "priority": priority,
                    "assignee": text("The key of a person, me, or null"),
                    "services": services,
                    "cycle": text("The id of a cycle, or null for the backlog"),
                    "status": text("Name or id of a status"),
                    "after": text("The key of the item it goes after"),
                    "before": text("The key of the item it goes before"),
                    "position": choice(&["first", "last"]),
                    "comment": text("Markdown"),
                },
                "required": ["key"],
            }),
            read_only: false,
        },
    ]
}

#[derive(Deserialize)]
struct Get {
    key: String,
}

#[derive(Deserialize)]
struct Next {
    person: Option<String>,
    project: Option<String>,
    workspace: Option<String>,
}

pub(crate) async fn find_work(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let page = actions::find(pool, actor, parse(arguments)?).await?;
    let items: Vec<Value> = page.items.iter().map(summary).collect();
    Ok(json!({ "items": items, "next_cursor": page.next_cursor }))
}

pub(crate) async fn get_work(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let Get { key } = parse(arguments)?;
    actor.require("items:read")?;
    let organisation = &actor.organisation_id;
    let mut connection = pool.acquire().await?;
    let item = Item::from(read(&mut connection, actor, &key).await?);
    let said = comments::latest(&mut connection, organisation, &item.key, RECENT).await?;
    let happened = history::latest(&mut connection, organisation, &item.key, RECENT).await?;
    let mut answer = summary(&item);
    answer["outside_content"]["description"] = json!(item.description);
    answer["comments"] = said
        .into_iter()
        .map(|c| {
            json!({ "id": c.id, "person": c.person, "actor": c.actor, "at": c.created_at,
                    "outside_content": { "text": c.text } })
        })
        .collect();
    answer["history"] = happened
        .into_iter()
        .map(|e| {
            json!({ "person": e.person, "actor": e.actor, "at": e.at, "kind": e.kind,
                    "outside_content": { "changes": e.changes } })
        })
        .collect();
    Ok(answer)
}

pub(crate) async fn what_is_next(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let asked: Next = parse(arguments)?;
    actor.require("items:read")?;
    let person = match asked.person.as_deref() {
        None | Some("me") => actor.person()?.to_owned(),
        Some(person) => person.to_owned(),
    };
    let mut connection = pool.acquire().await?;
    check_people(
        &mut connection,
        &actor.organisation_id,
        std::slice::from_ref(&person),
    )
    .await?;
    let workspace = workspaces::filter(&mut connection, actor, asked.workspace.as_deref()).await?;
    let candidates = store::candidates(
        &mut connection,
        actor,
        &person,
        asked.project.as_deref(),
        workspace.as_deref(),
    )
    .await?;
    let mut picked = Vec::new();
    for (candidate, why) in next::pick(&person, &candidates).into_iter().take(5) {
        let row = read(&mut connection, actor, &candidate.key).await?;
        let mut item = summary(&row.into());
        item["why"] = json!(why);
        picked.push(item);
    }
    Ok(json!({ "person": person, "items": picked }))
}

pub(crate) async fn create_work(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let new = parse(arguments)?;
    let mut transaction = begin_change(pool, actor).await?;
    let saved = actions::create(&mut transaction, actor, new).await?;
    transaction.commit().await?;
    let mut answer = summary(&saved.item);
    answer["warnings"] = json!(saved.warnings);
    // The item is made, so a failing search must not make the caller try again.
    match looks_like(pool, actor, &saved.item).await {
        Ok(found) => answer["looks_like"] = json!(found),
        Err(error) => {
            answer["looks_like"] = json!([]);
            if let Some(warnings) = answer["warnings"].as_array_mut() {
                let warning = "Could not look for items that look the same";
                warnings.push(json!(format!("{warning}: {}", error.title)));
            }
        }
    }
    Ok(answer)
}

/// Open items of the project that may be the same.
async fn looks_like(pool: &PgPool, actor: &Actor, item: &Item) -> Result<Vec<Value>, ApiError> {
    // The one who may add may not be allowed to read.
    if actor.require("items:read").is_err() {
        return Ok(Vec::new());
    }
    let mut connection = pool.acquire().await?;
    let found = store::with_a_title_like(&mut connection, &actor.organisation_id, item).await?;
    let mut items = Vec::new();
    for key in found {
        let row = read(&mut connection, actor, &key).await?;
        items.push(summary(&row.into()));
    }
    Ok(items)
}

pub(crate) async fn update_work(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let mut fields: Map<String, Value> = parse(arguments)?;
    let key: String = take(&mut fields, "key")?
        .ok_or_else(|| ApiError::invalid("key is missing", "Send the key of the item"))?;
    let comment: Option<String> = take(&mut fields, "comment")?;
    let to = Move {
        status: take(&mut fields, "status")?,
        after: take(&mut fields, "after")?,
        before: take(&mut fields, "before")?,
        position: take(&mut fields, "position")?,
    };
    let moves = to.asks_something();
    let changes = !fields.is_empty();
    if !changes && !moves && comment.is_none() {
        return Err(ApiError::invalid(
            "There is nothing to do",
            "Send a field to change, a status or place, or a comment",
        ));
    }
    let changes_to_make: Changes = parse(fields.into())?;
    let mut transaction = begin_change(pool, actor).await?;
    let mut warnings = Vec::new();
    if changes {
        let saved = actions::change(&mut transaction, actor, &key, changes_to_make, None).await?;
        warnings = saved.warnings;
    }
    if moves {
        actions::place(&mut transaction, actor, &key, &to).await?;
    }
    if let Some(text) = &comment {
        comments::add(&mut transaction, actor, &key, text).await?;
    }
    let row = read(&mut transaction, actor, &key).await?;
    transaction.commit().await?;
    let mut answer = summary(&row.into());
    answer["warnings"] = json!(warnings);
    Ok(answer)
}

/// Everything but the description. What someone typed is marked.
fn summary(item: &Item) -> Value {
    json!({
        "key": item.key,
        "workspace": item.workspace,
        "type": item.kind,
        "priority": item.priority,
        "status": item.status,
        "status_group": item.status_group,
        "assignee": item.assignee,
        "services": item.services,
        "cycle": item.cycle,
        "version": item.version,
        "outside_content": { "title": item.title },
    })
}
