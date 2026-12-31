//! Finding passages, with the full text search that is part of every Postgres.

use axum::{Json, extract::State};
use polder_core::{auth::Actor, error::ApiError, http::Query, workspaces};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use super::{List, cursor, required};
use crate::passages::searchable;

/// A cut-off after the words that Postgres picks, for words without an end.
const MAX_EXCERPT: usize = 300;

#[derive(Serialize, sqlx::FromRow)]
pub struct Found {
    pub page: String,
    pub title: String,
    /// The key of the workspace of the page.
    pub workspace: String,
    pub kind: String,
    /// Empty for the text before the first heading.
    pub heading: Option<String>,
    pub anchor: Option<String>,
    /// Plain text, not Markdown and not HTML.
    pub excerpt: String,
    /// The path in the screens of Docs, with the anchor.
    pub link: String,
}

#[derive(Deserialize)]
pub struct Question {
    pub q: String,
    /// The key of a workspace.
    pub workspace: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

/// Pages with every word in the title first, then by how well a passage fits. A
/// page gives at most 3 passages. When only the title fits, it gives its first.
pub async fn find(
    pool: &PgPool,
    actor: &Actor,
    question: Question,
) -> Result<List<Found>, ApiError> {
    actor.require("pages:read")?;
    let q = required("q", &question.q, 200)?;
    let mut connection = pool.acquire().await?;
    let asked = question.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    let limit = question.limit.unwrap_or(20).clamp(1, 50);
    let skip = cursor(question.cursor.as_deref())?.unwrap_or(0).max(0);
    let mut found: Vec<Found> = sqlx::query_as(
        r#"WITH asked AS (
             SELECT websearch_to_tsquery('english', $2) AS query,
                 tsvector_to_array(to_tsvector('english', $2)) AS words),
         fits AS (
             SELECT s.page, s.position, s.heading, s.anchor, s.text, p.title, w.key AS workspace, p.kind,
                 ts_filter(s.words, '{a}') @@ asked.query AS in_title,
                 ts_rank(s.words, asked.query) AS rank
             FROM passages s
             JOIN pages p ON p.organisation_id = s.organisation_id AND p.id = s.page
             JOIN workspaces w ON w.id = p.workspace_id
             CROSS JOIN asked
             WHERE s.organisation_id = $1 AND p.archived_at IS NULL
               AND ($3::text IS NULL OR p.workspace_id = $3)
               AND ($6::text[] IS NULL OR p.workspace_id = ANY($6))
               AND s.words @@ asked.query
               AND (s.position = 0
                    OR tsvector_to_array(ts_filter(s.words, '{b,d}')) && asked.words)),
         best AS (
             SELECT *, row_number() OVER (PARTITION BY page ORDER BY rank DESC, position) AS place
             FROM fits),
         shown AS (
             SELECT * FROM best WHERE place <= 3
             ORDER BY in_title DESC, rank DESC, page, position LIMIT $4 OFFSET $5)
         SELECT page, title, workspace, kind, heading, anchor,
             ts_headline('english', text, asked.query,
                 'StartSel="", StopSel="", MaxWords=35, MinWords=15') AS excerpt,
             '/pages/' || page || coalesce('#' || anchor, '') AS link
         FROM shown CROSS JOIN asked
         ORDER BY in_title DESC, rank DESC, page, position"#,
    )
    .bind(&actor.organisation_id)
    .bind(searchable(&q))
    .bind(workspace)
    .bind(limit + 1)
    .bind(skip)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    for passage in &mut found {
        if passage.excerpt.chars().count() > MAX_EXCERPT {
            passage.excerpt = passage.excerpt.chars().take(MAX_EXCERPT).collect();
        }
    }
    let more = found.len() as i64 > limit;
    found.truncate(limit as usize);
    Ok(List {
        items: found,
        next_cursor: more.then(|| (skip + limit).to_string()),
    })
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(question): Query<Question>,
) -> Result<Json<List<Found>>, ApiError> {
    find(&pool, &actor, question).await.map(Json)
}
