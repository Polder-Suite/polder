//! The queries on suggestions. Those that write ask for the workspace of the page only as
//! the proof that it may be changed.

use chrono::{DateTime, Utc};
use polder_core::{access::ChangeableWorkspace, audit, auth::Actor, error::ApiError, id};
use serde::Serialize;
use serde_json::json;
use sqlx::PgConnection;

use super::domain::{Decision, Stage};
use crate::{
    pages::{Edit, Edits},
    shared::Note,
};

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

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Suggestion {
    #[serde(skip)]
    pub seq: i64,
    pub id: String,
    pub page: String,
    pub page_title: String,
    /// The key of the workspace of the page.
    pub workspace: String,
    /// The revision that the writer had read.
    pub revision: i32,
    #[sqlx(json)]
    pub edits: Vec<Edit>,
    pub note: Option<Note>,
    /// `open`, `accepted` or `rejected`.
    #[sqlx(try_from = "String")]
    pub state: Stage,
    /// The writer, or whom an agent wrote it for. Empty for a service.
    pub person: Option<String>,
    pub actor: String,
    pub created_at: DateTime<Utc>,
    pub decided_by: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    pub decision_note: Option<Note>,
    /// The revision that accepting it made.
    pub accepted_revision: Option<i32>,
}

/// The suggestion, if the actor may see the page and what it was written for.
pub(super) async fn read(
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

/// Newest first. Without `page` those of every page. `before` is the cursor.
pub(super) async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    page: Option<&str>,
    state: Option<Stage>,
    workspace_id: Option<&str>,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<Suggestion>, sqlx::Error> {
    sqlx::query_as(concat!(
        select_suggestions!(),
        " WHERE s.organisation_id = $1
            AND ($2::text IS NULL OR s.page = $2)
            AND ($3::text IS NULL OR s.state = $3)
            AND ($4::text IS NULL OR p.workspace_id = $4)
            AND ($5::bigint IS NULL OR s.seq < $5)
            AND ($7::text[] IS NULL OR (p.workspace_id = ANY($7)
                AND (r.written_in IS NULL OR r.written_in = ANY($7))))
          ORDER BY s.seq DESC LIMIT $6"
    ))
    .bind(&actor.organisation_id)
    .bind(page)
    .bind(state.map(Stage::as_str))
    .bind(workspace_id)
    .bind(before)
    .bind(limit)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

pub(super) async fn insert(
    connection: &mut PgConnection,
    actor: &Actor,
    _: &ChangeableWorkspace,
    page: &str,
    revision: i32,
    edits: &Edits,
    note: Option<&Note>,
) -> Result<Suggestion, ApiError> {
    let id = id::new("sug");
    sqlx::query(
        "INSERT INTO suggestions
            (id, organisation_id, page, revision, edits, note, person_key, actor, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(&id)
    .bind(&actor.organisation_id)
    .bind(page)
    .bind(revision)
    .bind(json!(edits.as_slice()))
    .bind(note)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .execute(&mut *connection)
    .await?;
    let details = json!({ "page": page, "revision": revision });
    audit::record(connection, actor, "suggestion.created", &id, details).await?;
    read(connection, actor, &id).await
}

pub(super) async fn decide(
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
