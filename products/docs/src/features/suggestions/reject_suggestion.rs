//! Rejects a suggestion: `POST /v1/suggestions/{id}/reject`.

use crate::domain::edits::Edit;
use crate::domain::note::{Note, note_of};
use crate::domain::suggestion::{Decision, Stage};
use crate::shared::lock_organisation;
use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use polder_core::access::ChangeableWorkspace;
use polder_core::audit;
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use polder_core::http::Body;
use serde::{Deserialize, Serialize};
use serde_json::json;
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rejection {
    note: Option<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Body(body): Body<Rejection>,
) -> Result<Json<Suggestion>, ApiError> {
    decider(&actor)?;
    let note = note_of(body.note.as_deref())?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let suggestion = read(&mut transaction, &actor, &id).await?;
    let workspace_id = workspace_of_page(&mut transaction, &actor, &suggestion.page).await?;
    let workspace = actor.changeable_workspace(Some(&workspace_id))?;
    check_open(&suggestion)?;
    let decision = Decision::Rejected(note);
    let suggestion = decide(&mut transaction, &actor, &workspace, &id, decision).await?;
    transaction.commit().await?;
    Ok(Json(suggestion))
}

/// Only a person decides, however much the workspace allows an agent.
fn decider(actor: &Actor) -> Result<(), ApiError> {
    actor.require("pages:write")?;
    actor.person()?;
    Ok(())
}

fn check_open(suggestion: &Suggestion) -> Result<(), ApiError> {
    if suggestion.state == Stage::Open {
        return Ok(());
    }
    Err(ApiError::conflict(
        "suggestion_already_decided",
        format!(
            "The suggestion {} is already {}",
            suggestion.id,
            suggestion.state.as_str()
        ),
        format!(
            "Read who decided with GET /v1/suggestions/{}, and make a new suggestion if needed",
            suggestion.id
        ),
    ))
}

/// Of a page that the actor can see.
async fn workspace_of_page(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<String, ApiError> {
    let workspace: Option<String> = sqlx::query_scalar(
        "SELECT workspace_id FROM pages WHERE organisation_id = $1 AND id = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    workspace.ok_or_else(|| unknown(id))
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no page {id}"),
        "Find it with GET /v1/search?q={text} or GET /v1/pages",
    )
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

async fn decide(
    connection: &mut PgConnection,
    actor: &Actor,
    _: &ChangeableWorkspace,
    id: &str,
    decision: Decision,
) -> Result<Suggestion, ApiError> {
    let stage = decision.stage().as_str();
    sqlx::query(
        "UPDATE suggestions SET state = $3, decided_by = $4, decided_at = $5,
             decision_note = $6, accepted_revision = $7
         WHERE organisation_id = $1 AND id = $2 AND state = 'open'",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(stage)
    .bind(&actor.person_key)
    .bind(Utc::now())
    .bind(decision.note())
    .bind(decision.revision())
    .execute(&mut *connection)
    .await?;
    let suggestion = read(connection, actor, id).await?;
    let action = format!("suggestion.{stage}");
    let details = json!({ "page": suggestion.page, "revision": decision.revision() });
    audit::record(connection, actor, &action, id, details).await?;
    Ok(suggestion)
}
