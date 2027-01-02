//! What every feature needs: pages of a list, and the lock that every write takes.

use serde::Serialize;
use sqlx::PgConnection;

#[derive(Serialize)]
pub(crate) struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

/// How many a page has. Ask the database for one more, for [`Page::new`].
pub(crate) fn limit(asked: Option<i64>) -> i64 {
    asked.unwrap_or(50).clamp(1, 200)
}

impl<T> Page<T> {
    /// `found` has one more than `limit` when there is a next page.
    pub fn new(mut found: Vec<T>, limit: i64, cursor: impl Fn(&T) -> String) -> Self {
        let more = found.len() as i64 > limit;
        found.truncate(limit as usize);
        let next_cursor = found.last().filter(|_| more).map(cursor);
        Self {
            items: found,
            next_cursor,
        }
    }

    pub fn map<U>(self, each: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(each).collect(),
            next_cursor: self.next_cursor,
        }
    }
}

/// One change at a time per organisation, so that a sync and a person cannot collide.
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
