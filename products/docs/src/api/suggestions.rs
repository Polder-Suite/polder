//! Changes that someone proposes and a person accepts or rejects.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{DateTime, Utc};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query},
    id, workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{
    List, apply_edits, cursor, cut, edits_of, lock_organisation, note_of,
    pages::{self, Full, Why},
    revision_etag, revisions,
};
use crate::edits::{self, Edit};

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

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Open,
    Accepted,
    Rejected,
}

impl Stage {
    fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
        }
    }
}

#[derive(Serialize, sqlx::FromRow)]
pub struct Suggestion {
    #[serde(skip)]
    seq: i64,
    pub id: String,
    pub page: String,
    pub page_title: String,
    /// The key of the workspace of the page.
    pub workspace: String,
    /// The revision that the writer had read.
    pub revision: i32,
    #[sqlx(json)]
    pub edits: Vec<Edit>,
    pub note: Option<String>,
    /// `open`, `accepted` or `rejected`.
    pub state: String,
    /// The writer, or whom an agent wrote it for. Empty for a service.
    pub person: Option<String>,
    pub actor: String,
    pub created_at: DateTime<Utc>,
    pub decided_by: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    pub decision_note: Option<String>,
    /// The revision that accepting it made.
    pub accepted_revision: Option<i32>,
}

/// A suggestion with whether its edits still fit the page. Empty once decided.
#[derive(Serialize)]
pub struct Checked {
    #[serde(flatten)]
    pub suggestion: Suggestion,
    pub applies: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSuggestion {
    edits: Vec<Edit>,
    note: Option<String>,
    /// The revision that the edits were written for. Left out is the current one.
    revision: Option<i32>,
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

fn check(suggestion: Suggestion, body: &str) -> Checked {
    let applies =
        (suggestion.state == "open").then(|| edits::apply(body, &suggestion.edits).is_ok());
    Checked {
        suggestion,
        applies,
    }
}

/// The caller holds the lock of the organisation.
pub(crate) async fn create(
    connection: &mut PgConnection,
    actor: &Actor,
    page: &str,
    new: NewSuggestion,
) -> Result<Checked, ApiError> {
    actor.require("pages:write")?;
    let organisation = &actor.organisation_id;
    let edits = edits_of(new.edits)?;
    let note = note_of(new.note)?;
    let current = pages::read(connection, actor, page).await?;
    actor.require_change(Some(&current.summary.workspace_id))?;
    pages::check_not_archived(&current)?;
    let revision = new.revision.unwrap_or(current.summary.revision);
    let base = revisions::read(connection, actor, page, &revision.to_string()).await?;
    // Checked now, so that the writer hears about a mistake and not the reader.
    if apply_edits("edit_does_not_apply", page, &base.body, &edits)? == base.body {
        return Err(ApiError::invalid(
            "The suggestion changes nothing",
            "Send at least one edit with a find and another text in replace",
        ));
    }
    let id = id::new("sug");
    sqlx::query(
        "INSERT INTO suggestions
            (id, organisation_id, page, revision, edits, note, person_key, actor, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(&id)
    .bind(organisation)
    .bind(page)
    .bind(revision)
    .bind(json!(edits))
    .bind(&note)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .execute(&mut *connection)
    .await?;
    let details = json!({ "page": page, "revision": revision });
    audit::record(connection, actor, "suggestion.created", &id, details).await?;
    let suggestion = read(connection, actor, &id).await?;
    Ok(check(suggestion, &current.body))
}

pub async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(page): Path<String>,
    Body(new): Body<NewSuggestion>,
) -> Result<impl IntoResponse, ApiError> {
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let suggestion = create(&mut transaction, &actor, &page, new).await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(suggestion)))
}

#[derive(Deserialize, Default)]
pub struct Filter {
    pub state: Option<Stage>,
    /// The key of a workspace.
    pub workspace: Option<String>,
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

/// Newest first. Without `page` those of every page.
async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    page: Option<&str>,
    filter: Filter,
) -> Result<List<Suggestion>, ApiError> {
    let limit = filter.limit.unwrap_or(50).clamp(1, 200);
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(connection, actor, asked).await?;
    let suggestions: Vec<Suggestion> = sqlx::query_as(concat!(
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
    .bind(filter.state.map(Stage::as_str))
    .bind(workspace)
    .bind(cursor(filter.cursor.as_deref())?)
    .bind(limit + 1)
    .bind(actor.readable())
    .fetch_all(connection)
    .await?;
    Ok(cut(suggestions, limit, |s| s.seq.to_string()))
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<List<Suggestion>>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    find(&mut connection, &actor, None, filter).await.map(Json)
}

pub async fn list_of_page(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(page): Path<String>,
    Query(filter): Query<Filter>,
) -> Result<Json<List<Suggestion>>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    pages::read(&mut connection, &actor, &page).await?;
    find(&mut connection, &actor, Some(&page), filter)
        .await
        .map(Json)
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Checked>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let suggestion = read(&mut connection, &actor, &id).await?;
    let page = pages::read(&mut connection, &actor, &suggestion.page).await?;
    Ok(Json(check(suggestion, &page.body)))
}

/// Only a person decides, however much the workspace allows an agent.
fn decider(actor: &Actor) -> Result<(), ApiError> {
    actor.require("pages:write")?;
    actor.refuse_agent()?;
    actor.person()?;
    Ok(())
}

fn check_open(suggestion: &Suggestion) -> Result<(), ApiError> {
    if suggestion.state == "open" {
        return Ok(());
    }
    Err(ApiError::conflict(
        "suggestion_already_decided",
        format!(
            "The suggestion {} is already {}",
            suggestion.id, suggestion.state
        ),
        format!(
            "Read who decided with GET /v1/suggestions/{}, and make a new suggestion if needed",
            suggestion.id
        ),
    ))
}

async fn decide(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
    stage: Stage,
    note: Option<String>,
    accepted_revision: Option<i32>,
) -> Result<Suggestion, ApiError> {
    sqlx::query(
        "UPDATE suggestions SET state = $3, decided_by = $4, decided_at = $5,
             decision_note = $6, accepted_revision = $7
         WHERE organisation_id = $1 AND id = $2 AND state = 'open'",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(stage.as_str())
    .bind(&actor.person_key)
    .bind(Utc::now())
    .bind(note)
    .bind(accepted_revision)
    .execute(&mut *connection)
    .await?;
    let suggestion = read(connection, actor, id).await?;
    let action = format!("suggestion.{}", stage.as_str());
    let details = json!({ "page": suggestion.page, "revision": accepted_revision });
    audit::record(connection, actor, &action, id, details).await?;
    Ok(suggestion)
}

/// Applies the edits to the text as it is now, whatever changed since.
pub async fn accept(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    decider(&actor)?;
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let suggestion = read(&mut transaction, &actor, &id).await?;
    let old = pages::read(&mut transaction, &actor, &suggestion.page).await?;
    actor.require_change(Some(&old.summary.workspace_id))?;
    check_open(&suggestion)?;
    pages::check_not_archived(&old)?;
    let mut new = old.clone();
    new.body = apply_edits(
        "suggestion_does_not_apply",
        &suggestion.page,
        &old.body,
        &suggestion.edits,
    )
    .map_err(|mut error| {
        error.title = format!("The page changed since this suggestion. {}", error.title);
        error.fix = format!(
            "The suggestion is still open and the page is unchanged. Make the change yourself \
             with PATCH /v1/pages/{} if it is still needed, and then reject this suggestion.",
            suggestion.page
        );
        error
    })?;
    let why = Why {
        suggestion: Some(&id),
        ..Why::new("suggestion_accepted", suggestion.note.as_deref())
    };
    let page = pages::save(&mut transaction, &actor, &old, new, why).await?;
    let revision = page.summary.revision;
    let suggestion = decide(
        &mut transaction,
        &actor,
        &id,
        Stage::Accepted,
        None,
        Some(revision),
    )
    .await?;
    transaction.commit().await?;
    let answer: Value = json!({ "suggestion": suggestion, "page": Full::from(page) });
    Ok((revision_etag(revision), Json(answer)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rejection {
    note: Option<String>,
}

pub async fn reject(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Body(body): Body<Rejection>,
) -> Result<Json<Suggestion>, ApiError> {
    decider(&actor)?;
    let note = note_of(body.note)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let suggestion = read(&mut transaction, &actor, &id).await?;
    let page = pages::read(&mut transaction, &actor, &suggestion.page).await?;
    actor.require_change(Some(&page.summary.workspace_id))?;
    check_open(&suggestion)?;
    let suggestion = decide(&mut transaction, &actor, &id, Stage::Rejected, note, None).await?;
    transaction.commit().await?;
    Ok(Json(suggestion))
}
