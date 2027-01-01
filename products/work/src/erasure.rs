//! What Work forgets when an account or organisation is deleted.

use polder_core::erasure::{Erasing, Erasure, Renamed};
use sqlx::PgConnection;

pub(crate) const ERASURE: Erasure = Erasure {
    organisation,
    person,
};

fn organisation<'a>(connection: &'a mut PgConnection, id: &'a str) -> Erasing<'a> {
    Box::pin(async move {
        // In an order that leaves nothing pointing to what is gone.
        for statement in [
            "DELETE FROM comments WHERE organisation_id = $1",
            "DELETE FROM item_history WHERE organisation_id = $1",
            "DELETE FROM items WHERE organisation_id = $1",
            "DELETE FROM cycles WHERE organisation_id = $1",
            "DELETE FROM statuses WHERE organisation_id = $1",
            "DELETE FROM projects WHERE organisation_id = $1",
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
            "UPDATE comments SET person_key = $3 WHERE organisation_id = $1 AND person_key = $2",
            "UPDATE item_history SET
                 person_key = CASE WHEN person_key = $2 THEN $3 ELSE person_key END,
                 changes = rename_person(changes, $2, $3)
             WHERE organisation_id = $1
               AND (person_key = $2 OR position(to_jsonb($2::text)::text IN changes::text) > 0)",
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
