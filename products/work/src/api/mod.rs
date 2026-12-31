//! The API. The MCP tools use the same functions.

pub mod comments;
pub mod cycles;
pub mod items;
pub mod projects;

use polder_core::error::ApiError;
use serde::{Deserialize, Deserializer, Serialize};
use sqlx::PgConnection;

#[derive(Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize, Default)]
pub struct PageQuery {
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
pub(crate) fn page<T>(mut items: Vec<T>, limit: i64, key: impl Fn(&T) -> String) -> Page<T> {
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = items.last().filter(|_| more).map(key);
    Page { items, next_cursor }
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

/// For a field where leaving it out and sending null differ.
pub(crate) fn nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// One change at a time per organisation. That gives every item its own number and
/// place, and keeps the rules that look at several rows true.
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
