//! Says what someone should pick up: the tool `what_is_next`.

use crate::{
    domain::next::{self, Candidate},
    domain::{
        cycle::CycleId,
        item::{ItemKey, Kind, Priority, Title},
        project::{Group, StatusName},
    },
};
use polder_core::{
    auth::Actor,
    domain::Key,
    error::ApiError,
    mcp::{Tool, parse},
    people::check_people,
    workspaces,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

pub(crate) fn tool() -> Tool {
    Tool {
        name: "what_is_next",
        description: "What should be picked up now? Their own started items first, then \
                      their to do by priority, then unassigned items in the active cycle.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "person": text("The key of a person. Left out is who you act for."),
                "project": text("Leave it out for all projects"),
                "workspace": text("The key of a workspace. Leave it out for all of them."),
            },
        }),
        read_only: true,
    }
}

#[derive(Deserialize)]
struct Next {
    person: Option<String>,
    project: Option<String>,
    workspace: Option<String>,
}

pub(crate) async fn call(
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
    let candidates = candidates(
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
        let mut item = summary(&row);
        item["why"] = json!(why);
        picked.push(item);
    }
    Ok(json!({ "person": person, "items": picked }))
}

/// What is not done and is of this person or of nobody.
async fn candidates(
    connection: &mut PgConnection,
    actor: &Actor,
    person: &str,
    project: Option<&str>,
    workspace_id: Option<&str>,
) -> Result<Vec<Candidate>, sqlx::Error> {
    sqlx::query_as(
        r#"SELECT i.project || '-' || i.number AS key, s.grp AS "group", i.priority, i.assignee,
            coalesce(c.state = 'active', false) AS in_active_cycle, i.seq AS age
         FROM items i
         JOIN statuses s ON s.id = i.status
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         LEFT JOIN cycles c ON c.id = i.cycle
         WHERE i.organisation_id = $1 AND s.grp <> 'done'
           AND (i.assignee = $2 OR i.assignee IS NULL)
           AND ($3::text IS NULL OR i.project = $3)
           AND ($4::text IS NULL OR p.workspace_id = $4)
           AND ($5::text[] IS NULL OR p.workspace_id = ANY($5))"#,
    )
    .bind(&actor.organisation_id)
    .bind(person)
    .bind(project)
    .bind(workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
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
