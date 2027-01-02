//! Accepts a suggestion: `POST /v1/suggestions/{id}/accept`. The edits are applied to
//! the text as it is now, whatever changed since.

use crate::domain::edits::{Edit, apply_to_page};
use crate::domain::emoji::Emoji;
use crate::domain::note::Note;
use crate::domain::page::{Kind, PageBody, Services, Title, check_not_archived};
use crate::domain::passages::{Section, outline, searchable, split};
use crate::domain::suggestion::{Decision, Stage};
use crate::shared::lock_organisation;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::IntoResponse;
use chrono::{DateTime, Utc};
use polder_core::access::ChangeableWorkspace;
use polder_core::audit;
use polder_core::auth::Actor;
use polder_core::error::ApiError;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

/// The columns of a page.
macro_rules! columns {
    () => {
        "id, workspace_id,
         (SELECT key FROM workspaces w WHERE w.id = pages.workspace_id) AS workspace,
         collection_id AS collection,
         title, emoji, parent, position, kind, services, revision,
         created_by, created_actor, created_at, updated_by, updated_actor, updated_at,
         archived_at, '/pages/' || id AS link, body"
    };
}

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

#[derive(Serialize, sqlx::FromRow)]
struct Page {
    id: String,
    #[serde(skip)]
    workspace_id: String,
    /// The key of its workspace.
    workspace: String,
    /// The id of its collection.
    collection: String,
    title: Title,
    /// One emoji in front of the title.
    emoji: Option<Emoji>,
    parent: Option<String>,
    position: i32,
    #[sqlx(try_from = "String")]
    kind: Kind,
    services: Services,
    revision: i32,
    /// The writer, or whom an agent wrote it for. Empty for a service.
    created_by: Option<String>,
    /// `person`, `agent` or `service`.
    created_actor: String,
    created_at: DateTime<Utc>,
    updated_by: Option<String>,
    updated_actor: String,
    updated_at: DateTime<Utc>,
    archived_at: Option<DateTime<Utc>>,
    /// The path in the screens of Docs.
    link: String,
    /// Markdown.
    body: PageBody,
}

/// A page with its headings, so that the screens use the same anchors.
#[derive(Serialize)]
struct Full {
    #[serde(flatten)]
    page: Page,
    sections: Vec<Section>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    decider(&actor)?;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, &actor.organisation_id).await?;
    let suggestion = read_suggestion(&mut transaction, &actor, &id).await?;
    let old = read(&mut transaction, &actor, &suggestion.page).await?;
    let workspace = actor.changeable_workspace(Some(&old.workspace_id))?;
    check_open(&suggestion)?;
    check_not_archived(&old.id, old.archived_at)?;
    let body = apply_to_page(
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
    let page = if body == old.body {
        old
    } else {
        let page = write(&mut transaction, &actor, &workspace, &old.id, &body).await?;
        index(&mut transaction, &actor.organisation_id, &workspace, &page).await?;
        let note = suggestion.note.as_ref();
        remember(
            &mut transaction,
            &actor,
            &workspace,
            &page,
            note,
            &id,
            &["body"],
        )
        .await?;
        page
    };
    let revision = page.revision;
    let decision = Decision::Accepted(revision);
    let suggestion = decide(&mut transaction, &actor, &workspace, &id, decision).await?;
    transaction.commit().await?;
    let etag = [(header::ETAG, format!("\"rev-{revision}\""))];
    let sections = outline(page.body.as_str());
    let answer: Value = json!({ "suggestion": suggestion, "page": Full { page, sections } });
    Ok((etag, Json(answer)))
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
/// The suggestion, if the actor may see the page and what it was written for.
async fn read_suggestion(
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
    let suggestion = read_suggestion(connection, actor, id).await?;
    let action = format!("suggestion.{stage}");
    let details = json!({ "page": suggestion.page, "revision": decision.revision() });
    audit::record(connection, actor, &action, id, details).await?;
    Ok(suggestion)
}

/// The page, if the actor may see it.
async fn read(connection: &mut PgConnection, actor: &Actor, id: &str) -> Result<Page, ApiError> {
    let page: Option<Page> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM pages WHERE organisation_id = $1 AND id = $2
            AND ($3::text[] IS NULL OR workspace_id = ANY($3))"
    ))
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

/// Saves the page as the next revision, with this text.
async fn write(
    connection: &mut PgConnection,
    actor: &Actor,
    _: &ChangeableWorkspace,
    id: &str,
    body: &PageBody,
) -> Result<Page, sqlx::Error> {
    sqlx::query_as(concat!(
        "UPDATE pages SET body = $3, updated_by = $4, updated_actor = $5, updated_at = $6,
             revision = revision + 1
         WHERE organisation_id = $1 AND id = $2
         RETURNING ",
        columns!()
    ))
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(body)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(Utc::now())
    .fetch_one(connection)
    .await
}

/// Fills `passages` again from the title and text of a page. The workspace is only asked
/// for as the proof that it may be changed.
async fn index(
    connection: &mut PgConnection,
    organisation_id: &str,
    _: &ChangeableWorkspace,
    page: &Page,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM passages WHERE organisation_id = $1 AND page = $2")
        .bind(organisation_id)
        .bind(&page.id)
        .execute(&mut *connection)
        .await?;
    let mut headings = Vec::new();
    let mut anchors = Vec::new();
    let mut heading_words = Vec::new();
    let mut texts = Vec::new();
    let mut text_words = Vec::new();
    for passage in split(page.body.as_str()) {
        let mut words = passage.under.join("\n");
        if let Some(heading) = &passage.heading {
            words.push('\n');
            words.push_str(&heading.text);
        }
        heading_words.push(searchable(&words));
        let (heading, anchor) = passage.heading.map(|h| (h.text, h.anchor)).unzip();
        headings.push(heading);
        anchors.push(anchor);
        text_words.push(searchable(&passage.text));
        texts.push(passage.text);
    }
    sqlx::query(
        "INSERT INTO passages (organisation_id, page, position, heading, anchor, text, words)
         SELECT $1, $2, new.place - 1, new.heading, new.anchor, new.text,
             setweight(to_tsvector('english', $3), 'A')
             || setweight(to_tsvector('english', new.heading_words), 'B')
             || setweight(to_tsvector('english', new.text_words), 'D')
         FROM unnest($4::text[], $5::text[], $6::text[], $7::text[], $8::text[])
             WITH ORDINALITY AS new (heading, anchor, heading_words, text, text_words, place)",
    )
    .bind(organisation_id)
    .bind(&page.id)
    .bind(searchable(page.title.as_str()))
    .bind(headings)
    .bind(anchors)
    .bind(heading_words)
    .bind(texts)
    .bind(text_words)
    .execute(connection)
    .await?;
    Ok(())
}

/// Keeps the whole page as it is now.
async fn remember(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    page: &Page,
    note: Option<&Note>,
    suggestion: &str,
    changed: &[&str],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO revisions
            (organisation_id, page, revision, action, changed, title, body, parent, position, kind,
             services, note, suggestion, person_key, actor, at, written_in, emoji)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18)",
    )
    .bind(&actor.organisation_id)
    .bind(&page.id)
    .bind(page.revision)
    .bind("suggestion_accepted")
    .bind(changed)
    .bind(&page.title)
    .bind(&page.body)
    .bind(&page.parent)
    .bind(page.position)
    .bind(page.kind.as_str())
    .bind(&page.services)
    .bind(note)
    .bind(suggestion)
    .bind(&actor.person_key)
    .bind(actor.kind.as_str())
    .bind(page.updated_at)
    .bind(workspace.id())
    .bind(&page.emoji)
    .execute(&mut *connection)
    .await?;
    audit::record(
        connection,
        actor,
        "page.suggestion_accepted",
        &page.id,
        json!({
            "revision": page.revision,
            "changed": changed,
            "suggestion": suggestion,
            "restored_from": null,
        }),
    )
    .await
}
