//! The API. The MCP tools use the same functions.

pub mod collections;
pub mod pages;
pub mod revisions;
pub mod search;
pub mod suggestions;
pub mod workspaces;

use axum::http::{HeaderMap, HeaderName, StatusCode, header};
use polder_core::error::ApiError;
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::PgConnection;

use crate::edits::{self, Edit, Failed, Refusal};

/// The most characters in the body of a page.
pub(crate) const MAX_BODY: usize = 100_000;
const MAX_EDITS: usize = 50;
const MAX_NOTE: usize = 500;

#[derive(Serialize)]
pub struct List<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct ListQuery {
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

/// A cursor that is a number.
pub(crate) fn cursor(cursor: Option<&str>) -> Result<Option<i64>, ApiError> {
    cursor
        .map(|cursor| {
            cursor.parse().map_err(|_| {
                ApiError::invalid("The cursor is not valid", "Send next_cursor as you got it")
            })
        })
        .transpose()
}

/// Cuts a list that was read with one extra row, and returns the cursor.
pub(crate) fn cut<T>(mut items: Vec<T>, limit: i64, key: impl Fn(&T) -> String) -> List<T> {
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = items.last().filter(|_| more).map(key);
    List { items, next_cursor }
}

/// Text with something in it, without spaces around it.
pub(crate) fn required(what: &str, text: &str, max: usize) -> Result<String, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::invalid(
            format!("The {what} is empty"),
            format!("Send a {what}"),
        ));
    }
    limited(what, text, max)?;
    Ok(text.to_owned())
}

pub(crate) fn limited(what: &str, text: &str, max: usize) -> Result<(), ApiError> {
    if text.chars().count() > max {
        return Err(ApiError::invalid(
            format!("The {what} is too long"),
            format!("Use at most {max} characters"),
        ));
    }
    Ok(())
}

/// Why something changed. Only spaces is the same as leaving it out.
pub(crate) fn note_of(note: Option<String>) -> Result<Option<String>, ApiError> {
    note.filter(|note| !note.trim().is_empty())
        .map(|note| required("note", &note, MAX_NOTE))
        .transpose()
}

/// For a field where leaving it out and sending null differ.
pub(crate) fn nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

pub(crate) fn not_null<T>(field: &str, value: Option<T>) -> Result<T, ApiError> {
    value.ok_or_else(|| {
        ApiError::invalid(
            format!("{field} cannot be empty"),
            format!("Send a {field}, or leave it out to keep the current one"),
        )
    })
}

/// One change at a time per organisation. That keeps the order of pages without
/// gaps, the tree without cycles, and lets a suggestion be accepted only once.
pub(crate) async fn lock_organisation(
    connection: &mut PgConnection,
    organisation_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT 1 FROM organisations WHERE id = $1 FOR NO KEY UPDATE")
        .bind(organisation_id)
        .execute(connection)
        .await?;
    Ok(())
}

pub(crate) fn revision_etag(revision: i32) -> [(HeaderName, String); 1] {
    [(header::ETAG, format!("\"rev-{revision}\""))]
}

/// Checks `If-Match` against the current revision when it is sent.
pub(crate) fn check_revision(headers: &HeaderMap, revision: i32) -> Result<(), ApiError> {
    let Some(expected) = headers.get(header::IF_MATCH) else {
        return Ok(());
    };
    if expected == "*" || expected.as_bytes() == format!("\"rev-{revision}\"").as_bytes() {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::PRECONDITION_FAILED,
        "changed_by_someone_else",
        format!("This page is at \"rev-{revision}\" now, which is not the revision you sent"),
        "Read it again, apply your change and send the new ETag in If-Match",
    ))
}

pub(crate) fn require_if_match(headers: &HeaderMap) -> Result<(), ApiError> {
    if headers.contains_key(header::IF_MATCH) {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::PRECONDITION_REQUIRED,
        "if_match_required",
        "A change to a page needs the revision it is based on",
        "Read the page and send its ETag as If-Match, for example If-Match: \"rev-41\"",
    ))
}

/// Checks the number and size of edits, and makes their line endings the same as
/// those of a page.
pub(crate) fn edits_of(edits: Vec<Edit>) -> Result<Vec<Edit>, ApiError> {
    if edits.len() > MAX_EDITS {
        return Err(ApiError::invalid(
            "There are too many edits",
            format!("Send at most {MAX_EDITS} edits"),
        ));
    }
    edits
        .into_iter()
        .map(|edit| {
            limited("find of an edit", &edit.find, MAX_BODY)?;
            limited("replace of an edit", &edit.replace, MAX_BODY)?;
            Ok(Edit {
                find: edits::normalize(&edit.find),
                replace: edits::normalize(&edit.replace),
            })
        })
        .collect()
}

/// The new text, or an answer that says which edit failed and what to do.
pub(crate) fn apply_edits(
    code: &'static str,
    page: &str,
    text: &str,
    edits: &[Edit],
) -> Result<String, ApiError> {
    let new = edits::apply(text, edits).map_err(|failed| refused(code, page, edits, failed))?;
    limited("body", &new, MAX_BODY)?;
    Ok(new)
}

fn refused(code: &'static str, page: &str, edits: &[Edit], failed: Failed) -> ApiError {
    let Failed { index, refusal } = failed;
    let which = format!("Edit {} of {} (edits[{index}])", index + 1, edits.len());
    let find = edits.get(index).map_or("", |edit| edit.find.as_str());
    let mut shown: String = find.chars().take(80).collect();
    if shown.len() < find.len() {
        shown.push('…');
    }
    let (title, fix) = match refusal {
        Refusal::EmptyFind => (
            format!("{which} has an empty find"),
            format!(
                "Give edits[{index}] a find. To add text, find what is next to it and repeat \
                 that in replace. Only an empty page takes an empty find."
            ),
        ),
        Refusal::Missing => (
            format!("{which} cannot be applied: its find {shown:?} is not in the text"),
            format!(
                "Read the page with GET /v1/pages/{page} and copy the find of edits[{index}] \
                 exactly as it is there, with its spaces, line breaks and Markdown marks. Edits \
                 are applied in order, so an earlier edit may have changed it. Nothing was saved."
            ),
        ),
        Refusal::MoreThanOnce => (
            format!("{which} cannot be applied: its find {shown:?} is in the text more than once"),
            format!(
                "Make the find of edits[{index}] longer, with the text around it, until it \
                 occurs once. Nothing was saved."
            ),
        ),
    };
    ApiError::conflict(code, title, fix)
}
