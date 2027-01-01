//! The route for searching.

use axum::{Json, extract::State};
use polder_core::{auth::Actor, domain::Text, error::ApiError, http::Query, workspaces};
use serde::Deserialize;
use sqlx::PgPool;

use super::store::{self, Found};
use crate::shared::{List, cursor};

#[derive(Deserialize)]
pub(super) struct Question {
    q: String,
    /// The key of a workspace.
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

/// For the API and for the tool.
pub(super) async fn find(
    pool: &PgPool,
    actor: &Actor,
    question: Question,
) -> Result<List<Found>, ApiError> {
    actor.require("pages:read")?;
    let words = Text::<200>::parse("q", &question.q)?;
    let mut connection = pool.acquire().await?;
    let asked = question.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    let limit = question.limit.unwrap_or(20).clamp(1, 50);
    let skip = cursor(question.cursor.as_deref())?.unwrap_or(0).max(0);
    let workspace = workspace.as_deref();
    let mut found = store::find(
        &mut connection,
        actor,
        words.as_str(),
        workspace,
        limit + 1,
        skip,
    )
    .await?;
    let more = found.len() as i64 > limit;
    found.truncate(limit as usize);
    Ok(List {
        items: found,
        next_cursor: more.then(|| (skip + limit).to_string()),
    })
}

pub(super) async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(question): Query<Question>,
) -> Result<Json<List<Found>>, ApiError> {
    find(&pool, &actor, question).await.map(Json)
}
