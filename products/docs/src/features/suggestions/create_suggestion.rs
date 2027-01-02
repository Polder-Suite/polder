//! Proposes a change to a page: `POST /v1/pages/{id}/suggestions` and the tool
//! `suggest_edit`. The page does not change before a person accepts it.

use crate::domain::edits::{Edit, Edits, apply, apply_to_page};
use crate::domain::note::{Note, note_of};
use crate::domain::page::{PageBody, check_not_archived};
use crate::domain::suggestion::Stage;
use crate::shared::lock_organisation;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use polder_core::access::ChangeableWorkspace;
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use polder_core::http::Body;
use polder_core::mcp::{Tool, parse};
use polder_core::{audit, id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewSuggestion {
    edits: Vec<Edit>,
    note: Option<String>,
    /// The revision that the edits were written for. Left out is the current one.
    revision: Option<i32>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(page): Path<String>,
    Body(new): Body<NewSuggestion>,
) -> Result<impl IntoResponse, ApiError> {
    let suggestion = create(&pool, &actor, &page, new).await?;
    Ok((StatusCode::CREATED, Json(suggestion)))
}

pub(crate) fn tool() -> Tool {
    Tool {
        name: "suggest_edit",
        description: "Propose a change to an existing page. A person accepts or \
                      rejects it. The page does not change before that.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "page": text("The id of a page, such as pag_01K7"),
                "edits": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 50,
                    "description": "Applied in order, all or none",
                    "items": {
                        "type": "object",
                        "properties": {
                            "find": text("Text exactly as in the Markdown of the page. \
                                          It must occur once."),
                            "replace": text("What comes in its place"),
                        },
                        "required": ["find", "replace"],
                    },
                },
                "note": text("Why, for the person who decides. At most 500 characters."),
                "revision": { "type": "integer",
                    "description": "The revision you read. Left out is the current one." },
            },
            "required": ["page", "edits"],
        }),
        read_only: false,
    }
}

pub(crate) async fn call(
    pool: &PgPool,
    actor: &Actor,
    mut arguments: Value,
) -> Result<Value, ApiError> {
    let page = arguments
        .as_object_mut()
        .and_then(|fields| fields.remove("page"))
        .and_then(|page| page.as_str().map(str::to_owned));
    let page = page.ok_or_else(|| {
        ApiError::invalid(
            "page cannot be empty",
            "Send a page, or leave it out to keep the current one",
        )
    })?;
    let made = create(pool, actor, &page, parse(arguments)?).await?;
    let suggestion = made.suggestion;
    Ok(json!({
        "id": suggestion.id,
        "page": suggestion.page,
        "revision": suggestion.revision,
        "state": suggestion.state,
        "applies": made.applies,
        "outside_content": { "page_title": suggestion.page_title },
    }))
}

async fn create(
    pool: &PgPool,
    actor: &Actor,
    page: &str,
    new: NewSuggestion,
) -> Result<Checked, ApiError> {
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    actor.require("pages:write")?;
    let edits = Edits::parse(new.edits)?;
    let note = note_of(new.note.as_deref())?;
    let current = read_page(&mut transaction, actor, page).await?;
    let workspace = actor.changeable_workspace(Some(&current.workspace_id))?;
    check_not_archived(&current.id, current.archived_at)?;
    let revision = new.revision.unwrap_or(current.revision);
    let base = body_at(&mut transaction, actor, page, revision).await?;
    // Checked now, so that the writer hears about a mistake and not the reader.
    if apply_to_page("edit_does_not_apply", page, &base, edits.as_slice())? == base {
        return Err(ApiError::invalid(
            "The suggestion changes nothing",
            "Send at least one edit with a find and another text in replace",
        ));
    }
    let note = note.as_ref();
    let suggestion = insert(
        &mut transaction,
        actor,
        &workspace,
        page,
        revision,
        &edits,
        note,
    )
    .await?;
    transaction.commit().await?;
    Ok(check(suggestion, &current.body))
}

/// The text of a revision. One that was written in a hidden workspace is not there.
async fn body_at(
    connection: &mut PgConnection,
    actor: &Actor,
    page: &str,
    revision: i32,
) -> Result<PageBody, ApiError> {
    let body: Option<PageBody> = sqlx::query_scalar(
        "SELECT body FROM revisions WHERE organisation_id = $1 AND page = $2 AND revision = $3
           AND ($4::text[] IS NULL OR written_in IS NULL OR written_in = ANY($4))",
    )
    .bind(&actor.organisation_id)
    .bind(page)
    .bind(revision)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    body.ok_or_else(|| {
        ApiError::not_found(
            format!("The page {page} has no revision {revision}"),
            format!("Read the numbers with GET /v1/pages/{page}/revisions"),
        )
    })
}

async fn insert(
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

/// What of a page decides whether a change can be suggested.
#[derive(sqlx::FromRow)]
struct Current {
    id: String,
    workspace_id: String,
    revision: i32,
    archived_at: Option<DateTime<Utc>>,
    body: PageBody,
}

/// The page, if the actor may see it.
async fn read_page(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Current, ApiError> {
    let page: Option<Current> = sqlx::query_as(
        "SELECT id, workspace_id, revision, archived_at, body FROM pages
         WHERE organisation_id = $1 AND id = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    page.ok_or_else(|| unknown(id))
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no page {id}"),
        "Find it with GET /v1/search?q={text} or GET /v1/pages",
    )
}

/// An argument that is text.
fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}
