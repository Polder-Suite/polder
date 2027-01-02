//! One suggestion: `GET /v1/suggestions/{id}`.

use crate::domain::edits::{Edit, apply};
use crate::domain::note::Note;
use crate::domain::page::PageBody;
use crate::domain::suggestion::Stage;
use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use serde::Serialize;
use sqlx::{PgConnection, PgPool};

macro_rules! select_suggestions {
    () => {
        "SELECT s.id, s.page, p.title AS page_title, w.key AS workspace, s.revision, s.edits,
            s.note, s.state, s.person_key AS person, s.actor, s.created_at, s.decided_by,
            s.decided_at, s.decision_note, s.accepted_revision
         FROM suggestions s
         JOIN pages p ON p.organisation_id = s.organisation_id AND p.id = s.page
         JOIN workspaces w ON w.id = p.workspace_id
         JOIN revisions r ON r.organisation_id = s.organisation_id AND r.page = s.page
             AND r.revision = s.revision"
    };
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Suggestion {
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

/// A suggestion with whether its edits still fit the page. Empty once decided.
#[derive(Serialize)]
pub(super) struct Checked {
    #[serde(flatten)]
    suggestion: Suggestion,
    applies: Option<bool>,
}

fn check(suggestion: Suggestion, body: &PageBody) -> Checked {
    let applies =
        (suggestion.state == Stage::Open).then(|| apply(body.as_str(), &suggestion.edits).is_ok());
    Checked {
        suggestion,
        applies,
    }
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Checked>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let suggestion = read(&mut connection, &actor, &id).await?;
    let body = body_of_page(&mut connection, &actor, &suggestion.page).await?;
    Ok(Json(check(suggestion, &body)))
}

/// The suggestion, if the actor may see the page and what it was written for.
async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Suggestion, ApiError> {
    let suggestion: Option<Suggestion> = sqlx::query_as(concat!(
        select_suggestions!(),
        " WHERE s.organisation_id = $1 AND s.id = $2
            AND ($3::text[] IS NULL OR (p.workspace_id = ANY($3)
                AND (r.written_in IS NULL OR r.written_in = ANY($3))))"
    ))
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    suggestion.ok_or_else(|| {
        ApiError::not_found(
            format!("There is no suggestion {id}"),
            "Find it with GET /v1/suggestions?state=open",
        )
    })
}

/// The text of a page that the actor can see.
async fn body_of_page(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<PageBody, ApiError> {
    let body: Option<PageBody> = sqlx::query_scalar(
        "SELECT body FROM pages WHERE organisation_id = $1 AND id = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    body.ok_or_else(|| unknown(id))
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no page {id}"),
        "Find it with GET /v1/search?q={text} or GET /v1/pages",
    )
}
