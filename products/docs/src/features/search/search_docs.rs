//! Finds passages, with the full text search that is part of every Postgres:
//! `GET /v1/search` and the tool `search_docs`.

use crate::domain::passages::searchable;
use crate::shared::{List, cursor};
use axum::Json;
use axum::extract::State;
use polder_core::auth::Actor;
use polder_core::domain::Text;
use polder_core::error::ApiError;
use polder_core::http::Query;
use polder_core::mcp::{Tool, parse};
use polder_core::workspaces;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
pub(super) struct Question {
    q: String,
    /// The key of a workspace.
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

/// A cut-off after the words that Postgres picks, for words without an end.
const MAX_EXCERPT: usize = 300;

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Found {
    page: String,
    title: String,
    /// The key of the workspace of the page.
    workspace: String,
    kind: String,
    /// Empty for the text before the first heading.
    heading: Option<String>,
    anchor: Option<String>,
    /// Plain text, not Markdown and not HTML.
    excerpt: String,
    /// The path in the screens of Docs, with the anchor.
    link: String,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(question): Query<Question>,
) -> Result<Json<List<Found>>, ApiError> {
    find(&pool, &actor, question).await.map(Json)
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "search_docs",
        description: "What do we know about this? Finds passages that have all the \
                      words. Read more with read_page and the anchor as section.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "q": text("A few words. \"Quotes\" keep words together, OR gives a \
                           choice and -word leaves out."),
                "workspace": text("The key of a workspace. Leave it out for all of them."),
                "limit": { "type": "integer", "minimum": 1, "maximum": 50 },
                "cursor": text("next_cursor of the last answer"),
            },
            "required": ["q"],
        }),
        read_only: true,
    }
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let found = find(pool, actor, parse(arguments)?).await?;
    let items: Vec<Value> = found
        .items
        .into_iter()
        .map(|passage| {
            json!({
                "page": passage.page,
                "workspace": passage.workspace,
                "kind": passage.kind,
                "anchor": passage.anchor,
                "link": passage.link,
                "outside_content": {
                    "title": passage.title,
                    "heading": passage.heading,
                    "excerpt": passage.excerpt,
                },
            })
        })
        .collect();
    Ok(json!({ "items": items, "next_cursor": found.next_cursor }))
}

async fn find(pool: &PgPool, actor: &Actor, question: Question) -> Result<List<Found>, ApiError> {
    actor.require("pages:read")?;
    let words = Text::<200>::parse("q", &question.q)?;
    let mut connection = pool.acquire().await?;
    let asked = question.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, actor, asked).await?;
    let limit = question.limit.unwrap_or(20).clamp(1, 50);
    let skip = cursor(question.cursor.as_deref())?.unwrap_or(0).max(0);
    let workspace = workspace.as_deref();
    let mut found = select(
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

/// Pages with every word in the title first, then by how well a passage fits. A
/// page gives at most 3 passages. When only the title fits, it gives its first.
async fn select(
    connection: &mut PgConnection,
    actor: &Actor,
    words: &str,
    workspace_id: Option<&str>,
    limit: i64,
    skip: i64,
) -> Result<Vec<Found>, sqlx::Error> {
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
    .bind(searchable(words))
    .bind(workspace_id)
    .bind(limit)
    .bind(skip)
    .bind(actor.readable())
    .fetch_all(connection)
    .await?;
    for passage in &mut found {
        if passage.excerpt.chars().count() > MAX_EXCERPT {
            passage.excerpt = passage.excerpt.chars().take(MAX_EXCERPT).collect();
        }
    }
    Ok(found)
}

/// An argument that is text.
fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
