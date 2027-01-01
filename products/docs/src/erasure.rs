//! What Docs forgets when an account or organisation is deleted.

use polder_core::erasure::{Erasing, Erasure, Renamed};
use sqlx::PgConnection;

pub(crate) const ERASURE: Erasure = Erasure {
    organisation,
    person,
};

fn organisation<'a>(connection: &'a mut PgConnection, id: &'a str) -> Erasing<'a> {
    Box::pin(async move {
        // In an order that leaves nothing pointing to what is gone. Revisions and
        // suggestions point to each other, so they go in one statement.
        for statement in [
            "DELETE FROM passages WHERE organisation_id = $1",
            "WITH gone AS (DELETE FROM revisions WHERE organisation_id = $1)
             DELETE FROM suggestions WHERE organisation_id = $1",
            "DELETE FROM pages WHERE organisation_id = $1",
            "DELETE FROM collections WHERE organisation_id = $1",
            "DELETE FROM workspace_settings WHERE organisation_id = $1",
        ] {
            sqlx::query(statement)
                .bind(id)
                .execute(&mut *connection)
                .await?;
        }
        Ok(())
    })
}

fn person<'a>(connection: &'a mut PgConnection, renamed: &'a Renamed) -> Erasing<'a> {
    Box::pin(async move {
        for statement in [
            "UPDATE revisions SET person_key = $3 WHERE organisation_id = $1 AND person_key = $2",
            "UPDATE suggestions SET
                 person_key = CASE WHEN person_key = $2 THEN $3 ELSE person_key END,
                 decided_by = CASE WHEN decided_by = $2 THEN $3 ELSE decided_by END
             WHERE organisation_id = $1 AND (person_key = $2 OR decided_by = $2)",
        ] {
            sqlx::query(statement)
                .bind(&renamed.organisation_id)
                .bind(&renamed.old_key)
                .bind(&renamed.new_key)
                .execute(&mut *connection)
                .await?;
        }
        Ok(())
    })
}
