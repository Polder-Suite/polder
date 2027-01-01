//! What every feature uses: lists in pages, fields that can be cleared, and the lock.

use polder_core::{auth::Actor, error::ApiError};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use sqlx::{PgPool, Postgres, Transaction};

#[derive(Serialize)]
pub(crate) struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize, Default)]
pub(crate) struct PageQuery {
    pub limit: Option<i64>,
    pub cursor: Option<String>,
}

/// How many a list returns.
pub(crate) fn limit(asked: Option<i64>) -> i64 {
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
pub(crate) fn page<T>(mut items: Vec<T>, limit: i64, key: impl Fn(&T) -> String) -> Page<T> {
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let next_cursor = items.last().filter(|_| more).map(key);
    Page { items, next_cursor }
}

/// For a field where leaving it out and sending null differ.
pub(crate) fn nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Takes one field out of an object, so that the rest can be read as something else.
pub(crate) fn take<T: DeserializeOwned>(
    fields: &mut Map<String, Value>,
    name: &str,
) -> Result<Option<T>, ApiError> {
    fields
        .remove(name)
        .map(serde_json::from_value::<Option<T>>)
        .transpose()
        .map(Option::flatten)
        .map_err(|error| ApiError::invalid(format!("{name}: {error}"), "Check the value"))
}

/// Begins a change, and waits for the lock of the organisation before anything is read.
///
/// One change at a time per organisation. That gives every item its own number and
/// place, and keeps the rules that look at several rows true. Every write in Work starts
/// here, and the lock is held until the transaction ends.
pub(crate) async fn begin_change(
    pool: &PgPool,
    actor: &Actor,
) -> Result<Transaction<'static, Postgres>, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    sqlx::query("SELECT 1 FROM organisations WHERE id = $1 FOR NO KEY UPDATE")
        .bind(&actor.organisation_id)
        .execute(&mut *transaction)
        .await?;
    Ok(transaction)
}
