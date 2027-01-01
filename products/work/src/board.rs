//! The board: the items of a project in columns, one for each status.

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use polder_core::{auth::Actor, error::ApiError, http::Query, workspaces};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    items::{self, Item},
    projects,
};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/projects/{key}/board", get(board))
}

#[derive(Deserialize, Default)]
struct BoardQuery {
    /// The id of a cycle, or `none` for the backlog.
    cycle: Option<String>,
    /// The most items per column.
    limit: Option<i64>,
    /// The columns of a project in another workspace are empty.
    workspace: Option<String>,
}

async fn board(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Query(query): Query<BoardQuery>,
) -> Result<Json<Value>, ApiError> {
    actor.require("items:read")?;
    actor.require("projects:read")?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    // One snapshot, so that a card being moved is in exactly one column.
    let mut transaction = pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    let project = projects::read(&mut transaction, &actor, &key)
        .await?
        .ok_or_else(|| projects::unknown(&key))?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut transaction, &actor, asked).await?;
    // A project is in one workspace, so this shows all of its cards or none.
    let is_elsewhere = workspace.is_some() && asked != Some(project.workspace.as_str());
    let mut columns = Vec::new();
    for status in &project.statuses {
        let (items, total) = items::column(
            &mut transaction,
            &actor.organisation_id,
            &project.key,
            &status.id,
            query.cycle.as_deref(),
            if is_elsewhere { 0 } else { limit },
        )
        .await?;
        let total = if is_elsewhere { 0 } else { total };
        columns.push(json!({
            "id": status.id,
            "name": status.name,
            "group": status.group,
            "total": total,
            "more": total > items.len() as i64,
            "items": items.iter().map(card).collect::<Vec<Value>>(),
        }));
    }
    Ok(Json(json!({
        "project": {
            "key": project.key,
            "name": project.name,
            "workspace": project.workspace,
            "version": project.version,
        },
        "cycle": query.cycle,
        "columns": columns,
    })))
}

/// An item without its description.
fn card(item: &Item) -> Value {
    let mut card = json!(item);
    if let Some(card) = card.as_object_mut() {
        card.remove("description");
    }
    card
}
