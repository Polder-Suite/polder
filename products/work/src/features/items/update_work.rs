//! Changes, moves and comments on an item at once: the tool `update_work`.

use super::{
    change_item::{Changes, change},
    move_item::place,
};
use crate::{
    domain::{
        cycle::CycleId,
        item::{ItemKey, Kind, Move, Priority, Title},
        project::{Group, StatusName},
    },
    features::comments::add_comment::add,
    shared::{begin_change, take},
};
use polder_core::{
    auth::Actor,
    domain::Key,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde_json::Map;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

pub(crate) fn tool() -> Tool {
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
                "type": choice(&["task", "bug", "story"]),
                "priority": choice(&["urgent", "high", "medium", "low"]),
                "assignee": text("The key of a person, me, or null"),
                "services": { "type": "array", "items": { "type": "string" },
                    "description": "Keys of services, such as checkout-api" },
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
    }
}

pub(crate) async fn call(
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
        let saved = change(&mut transaction, actor, &key, changes_to_make, None).await?;
        warnings = saved.warnings;
    }
    if moves {
        place(&mut transaction, actor, &key, &to).await?;
    }
    if let Some(text) = &comment {
        add(&mut transaction, actor, &key, text).await?;
    }
    let row = read(&mut transaction, actor, &key).await?;
    transaction.commit().await?;
    let mut answer = summary(&row);
    answer["warnings"] = json!(warnings);
    Ok(answer)
}

/// What the tool answers about an item.
#[derive(sqlx::FromRow)]
struct Summary {
    key: String,
    workspace: String,
    #[sqlx(rename = "type")]
    kind: Kind,
    priority: Priority,
    status: StatusName,
    status_group: Group,
    assignee: Option<String>,
    services: Vec<Key>,
    cycle: Option<CycleId>,
    version: i32,
    title: Title,
}

async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Summary, ApiError> {
    let item = ItemKey::parse(key).ok_or_else(|| unknown(key))?;
    let found: Option<Summary> = sqlx::query_as(
        "SELECT i.project || '-' || i.number AS key, w.key AS workspace, i.type, i.priority,
            s.name AS status, s.grp AS status_group, i.assignee, i.services, i.cycle,
            i.version, i.title
         FROM items i
         JOIN statuses s ON s.id = i.status
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         JOIN workspaces w ON w.id = p.workspace_id
         WHERE i.organisation_id = $1 AND i.project = $2 AND i.number = $3
           AND ($4::text[] IS NULL OR p.workspace_id = ANY($4))",
    )
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    found.ok_or_else(|| unknown(key))
}

/// Everything but the description. What someone typed is marked.
fn summary(item: &Summary) -> Value {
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

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items?q={text}",
    )
}

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn choice(values: &[&str]) -> Value {
    json!({ "type": "string", "enum": values })
}
