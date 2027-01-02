//! What every feature needs: pages of a list, and the lock that every write takes.

use polder_core::error::ApiError;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

#[derive(Serialize)]
pub(crate) struct List<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize, Default)]
pub(crate) struct ListQuery {
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

/// How many a list gives: what was asked, within bounds.
pub(crate) fn limit_of(asked: Option<i64>) -> i64 {
    asked.unwrap_or(50).clamp(1, 200)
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
