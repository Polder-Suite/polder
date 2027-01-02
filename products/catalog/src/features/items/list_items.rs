//! Lists items: `GET /v1/items` and the tool `find_item`.

use crate::{
    domain::item::{Kind, Lifecycle, PropertyFilter},
    shared::{Page, limit},
};
use axum::{Json, extract::State};
use polder_core::{
    auth::Actor,
    domain::Key,
    error::ApiError,
    http::Query,
    mcp::{Tool, parse},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
pub(super) struct Filter {
    /// The key of a workspace.
    workspace: Option<String>,
    kind: Option<String>,
    owner: Option<String>,
    /// Retired items are left out when it is not given.
    lifecycle: Option<String>,
    /// One property, as `name:value`.
    property: Option<String>,
    q: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Item {
    key: Key,
    /// The key of its workspace.
    workspace: String,
    name: String,
    description: Option<String>,
    owner: Option<Key>,
    kind: Kind,
    properties: Value,
    lifecycle: Lifecycle,
    /// Every source that knew this item stopped seeing it.
    missing: bool,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<Page<Item>>, ApiError> {
    find(&pool, &actor, filter).await.map(Json)
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "find_item",
        description: "Which server, database, domain or other item is this, and who \
                      owns it?",
        input_schema: json!({
            "type": "object",
            "properties": {
                "workspace": text("The key of a workspace. Leave it out for all of them."),
                "q": text("Part of the key, name or description"),
                "kind": { "type": "string", "enum": Kind::ALL },
                "owner": text("The key of a team"),
                "lifecycle": {
                    "type": "string",
                    "enum": Lifecycle::ALL,
                    "description": "Retired items are left out without it",
                },
                "property": text("name:value, for example environment:production"),
                "cursor": text("next_cursor of the last answer"),
            },
        }),
        read_only: true,
    }
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let page = find(pool, actor, parse(arguments)?).await?;
    Ok(json!(page.map(mark_outside)))
}

async fn find(pool: &PgPool, actor: &Actor, filter: Filter) -> Result<Page<Item>, ApiError> {
    actor.require("services:read")?;
    let kind = filter.kind.as_deref().map(Kind::parse).transpose()?;
    let lifecycle = filter.lifecycle.as_deref().map(Lifecycle::parse);
    let lifecycle = lifecycle.transpose()?;
    let property = filter.property.as_deref().map(PropertyFilter::parse);
    let property = property.transpose()?;
    let limit = limit(filter.limit);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let wanted = Wanted {
        workspace_id: workspaces::filter(&mut connection, actor, asked).await?,
        kind,
        owner: filter.owner,
        lifecycle,
        property,
        q: filter.q,
        cursor: filter.cursor,
    };
    let found = select(&mut connection, actor, &wanted, limit + 1).await?;
    Ok(Page::new(found, limit, |item| item.key.to_string()))
}

/// What the list is narrowed down to. The text in it is only compared with.
struct Wanted {
    /// The id, and only of one that the actor can see.
    workspace_id: Option<String>,
    kind: Option<Kind>,
    owner: Option<String>,
    lifecycle: Option<Lifecycle>,
    property: Option<PropertyFilter>,
    q: Option<String>,
    cursor: Option<String>,
}

/// By key, and only what the actor can see.
async fn select(
    connection: &mut PgConnection,
    actor: &Actor,
    wanted: &Wanted,
    limit: i64,
) -> Result<Vec<Item>, sqlx::Error> {
    let property = wanted.property.as_ref();
    sqlx::query_as(
        "SELECT key, workspace, name, description, owner, kind, properties, lifecycle, missing
         FROM item_view
         WHERE organisation_id = $1 AND ($2::text IS NULL OR owner = $2)
           AND ($3::text IS NULL
                OR position(lower($3) IN lower(concat_ws(' ', key, name, description))) > 0)
           AND ($4::text IS NULL OR key > $4)
           AND ($6::text IS NULL OR kind = $6)
           AND CASE WHEN $7::text IS NULL THEN lifecycle <> 'retired' ELSE lifecycle = $7 END
           AND ($8::text IS NULL OR properties ->> $8 = $9)
           AND ($10::text IS NULL OR workspace_id = $10)
           AND ($11::text[] IS NULL OR workspace_id = ANY($11))
         ORDER BY key LIMIT $5",
    )
    .bind(&actor.organisation_id)
    .bind(&wanted.owner)
    .bind(&wanted.q)
    .bind(&wanted.cursor)
    .bind(limit)
    .bind(wanted.kind)
    .bind(wanted.lifecycle)
    .bind(property.map(|property| &property.name))
    .bind(property.map(|property| &property.value))
    .bind(&wanted.workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// A source may have written the name, the description and the properties.
fn mark_outside(item: Item) -> Value {
    json!({
        "key": item.key,
        "workspace": item.workspace,
        "kind": item.kind,
        "owner": item.owner,
        "lifecycle": item.lifecycle,
        "missing": item.missing,
        "outside_content": {
            "name": item.name,
            "description": item.description,
            "properties": item.properties,
        },
    })
}

/// An argument that is text.
fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
