//! The routes for suggestions.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use polder_core::{
    auth::Actor,
    error::ApiError,
    http::{Body, Query},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{
    domain::{Decision, Stage},
    store::{self, Suggestion},
};
use crate::{
    pages::{self, Edit, Edits, Full, PageBody, apply_to_page, revision_etag},
    revisions::{self, Action},
    shared::{List, cursor, cut, limit_of, lock_organisation, note_of},
};

/// A suggestion with whether its edits still fit the page. Empty once decided.
#[derive(Serialize)]
pub(super) struct Checked {
    #[serde(flatten)]
    pub suggestion: Suggestion,
    pub applies: Option<bool>,
}

fn check(suggestion: Suggestion, body: &PageBody) -> Checked {
    let applies = (suggestion.state == Stage::Open)
        .then(|| pages::apply(body.as_str(), &suggestion.edits).is_ok());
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

/// For the API and for the tool.
pub(super) async fn create(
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
    let current = pages::read(&mut transaction, actor, page).await?;
    let workspace = actor.changeable_workspace(Some(&current.summary.workspace_id))?;
    pages::check_not_archived(&current)?;
    let revision = new.revision.unwrap_or(current.summary.revision);
    let base = revisions::read(&mut transaction, actor, page, &revision.to_string()).await?;
    // Checked now, so that the writer hears about a mistake and not the reader.
    if apply_to_page("edit_does_not_apply", page, &base.body, edits.as_slice())? == base.body {
        return Err(ApiError::invalid(
            "The suggestion changes nothing",
            "Send at least one edit with a find and another text in replace",
        ));
    }
    let note = note.as_ref();
    let suggestion = store::insert(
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

pub(super) async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(page): Path<String>,
    Body(new): Body<NewSuggestion>,
) -> Result<impl IntoResponse, ApiError> {
    let suggestion = create(&pool, &actor, &page, new).await?;
    Ok((StatusCode::CREATED, Json(suggestion)))
}

#[derive(Deserialize, Default)]
pub(super) struct Filter {
    state: Option<Stage>,
    /// The key of a workspace.
    workspace: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

/// Newest first. Without `page` those of every page.
async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    page: Option<&str>,
    filter: Filter,
) -> Result<Json<List<Suggestion>>, ApiError> {
    let limit = limit_of(filter.limit);
    let asked = filter.workspace.as_deref();
    let workspace = workspaces::filter(connection, actor, asked).await?;
    let suggestions = store::list(
        connection,
        actor,
        page,
        filter.state,
        workspace.as_deref(),
        cursor(filter.cursor.as_deref())?,
        limit + 1,
    )
    .await?;
    Ok(Json(cut(suggestions, limit, |s| s.seq.to_string())))
}

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(filter): Query<Filter>,
) -> Result<Json<List<Suggestion>>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    find(&mut connection, &actor, None, filter).await
}

pub(super) async fn list_of_page(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(page): Path<String>,
    Query(filter): Query<Filter>,
) -> Result<Json<List<Suggestion>>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    pages::read(&mut connection, &actor, &page).await?;
    find(&mut connection, &actor, Some(&page), filter).await
}

pub(super) async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<Json<Checked>, ApiError> {
    actor.require("pages:read")?;
    let mut connection = pool.acquire().await?;
    let suggestion = store::read(&mut connection, &actor, &id).await?;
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

/// Applies the edits to the text as it is now, whatever changed since.
pub(super) async fn accept(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    decider(&actor)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let suggestion = store::read(&mut transaction, &actor, &id).await?;
    let old = pages::read(&mut transaction, &actor, &suggestion.page).await?;
    let workspace = actor.changeable_workspace(Some(&old.summary.workspace_id))?;
    check_open(&suggestion)?;
    pages::check_not_archived(&old)?;
    let mut new = old.clone();
    new.body = apply_to_page(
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
    let action = Action::SuggestionAccepted(&id);
    let note = suggestion.note.as_ref();
    let page = pages::save(
        &mut transaction,
        &actor,
        &workspace,
        &old,
        new,
        action,
        note,
    )
    .await?;
    let revision = page.summary.revision;
    let decision = Decision::Accepted(revision);
    let suggestion = store::decide(&mut transaction, &actor, &workspace, &id, decision).await?;
    transaction.commit().await?;
    let answer: Value = json!({ "suggestion": suggestion, "page": Full::from(page) });
    Ok((revision_etag(revision), Json(answer)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rejection {
    note: Option<String>,
}

pub(super) async fn reject(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    Body(body): Body<Rejection>,
) -> Result<Json<Suggestion>, ApiError> {
    decider(&actor)?;
    let note = note_of(body.note.as_deref())?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let suggestion = store::read(&mut transaction, &actor, &id).await?;
    let page = pages::read(&mut transaction, &actor, &suggestion.page).await?;
    let workspace = actor.changeable_workspace(Some(&page.summary.workspace_id))?;
    check_open(&suggestion)?;
    let decision = Decision::Rejected(note);
    let suggestion = store::decide(&mut transaction, &actor, &workspace, &id, decision).await?;
    transaction.commit().await?;
    Ok(Json(suggestion))
}
