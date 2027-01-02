//! The suggestions of one page, newest first: `GET /v1/pages/{id}/suggestions`.

use crate::domain::edits::Edit;
use crate::domain::note::Note;
use crate::domain::suggestion::Stage;
use crate::shared::{List, cursor, cut, limit_of};
use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use polder_core::http::Query;
use polder_core::workspaces;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};

macro_rules! select_suggestions {
    () => {
        "SELECT s.seq, s.id, s.page, p.title AS page_title, w.key AS workspace, s.revision, s.edits,
            s.note, s.state, s.person_key AS person, s.actor, s.created_at, s.decided_by,
            s.decided_at, s.decision_note, s.accepted_revision
         FROM suggestions s
         JOIN pages p ON p.organisation_id = s.organisation_id AND p.id = s.page
         JOIN workspaces w ON w.id = p.workspace_id
         JOIN revisions r ON r.organisation_id = s.organisation_id AND r.page = s.page
             AND r.revision = s.revision"
    };
}

#[derive(Deserialize)]
pub(super) struct Filter {
    state: Option<Stage>,
    /// The key of a workspace.
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Suggestion {
    #[serde(skip)]
    seq: i64,
    id: String,
    page: String,
    page_title: String,
    /// The key of the workspace of the page.
    workspace: String,
    /// The revision that the writer had read.
    revision: i32,
    #[sqlx(json)]
    edits: Vec<Edit>,
    note: Option<Note>,
    /// `open`, `accepted` or `rejected`.
    #[sqlx(try_from = "String")]
    state: Stage,
    /// The writer, or whom an agent wrote it for. Empty for a service.
    person: Option<String>,
    actor: String,
    created_at: DateTime<Utc>,
    decided_by: Option<String>,
    decided_at: Option<DateTime<Utc>>,
    decision_note: Option<Note>,
    /// The revision that accepting it made.
    accepted_revision: Option<i32>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(page): Path<String>,
    Query(filter): Query<Filter>,
) -> Result<Json<List<Suggestion>>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    check_page(&mut connection, &actor, &page).await?;
    let limit = limit_of(filter.limit);
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, &actor, asked).await?;
    let before = cursor(filter.cursor.as_deref())?;
    let suggestions: Vec<Suggestion> = sqlx::query_as(concat!(
        select_suggestions!(),
        " WHERE s.organisation_id = $1
            AND s.page = $2
            AND ($3::text IS NULL OR s.state = $3)
            AND ($4::text IS NULL OR p.workspace_id = $4)
            AND ($5::bigint IS NULL OR s.seq < $5)
            AND ($7::text[] IS NULL OR (p.workspace_id = ANY($7)
                AND (r.written_in IS NULL OR r.written_in = ANY($7))))
          ORDER BY s.seq DESC LIMIT $6"
    ))
    .bind(&actor.organisation_id)
    .bind(page)
    .bind(filter.state.map(Stage::as_str))
    .bind(workspace)
    .bind(before)
    .bind(limit + 1)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    Ok(Json(cut(suggestions, limit, |s| s.seq.to_string())))
}

/// Refuses a page that the actor cannot see.
async fn check_page(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<(), ApiError> {
    let found: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages WHERE organisation_id = $1 AND id = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3)))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_one(connection)
    .await?;
    if found {
        return Ok(());
    }
    Err(unknown(id))
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no page {id}"),
        "Find it with GET /v1/search?q={text} or GET /v1/pages",
    )
}
