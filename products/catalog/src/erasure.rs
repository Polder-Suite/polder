//! What Catalog forgets when an account or organisation is deleted.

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
            "DELETE FROM changes WHERE organisation_id = $1",
            "DELETE FROM relations WHERE organisation_id = $1",
            "DELETE FROM item_sources WHERE organisation_id = $1",
            "DELETE FROM items WHERE organisation_id = $1",
            "DELETE FROM teams WHERE organisation_id = $1",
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
        sqlx::query(
            "UPDATE teams SET members = array_replace(members, $2, $3), version = version + 1
             WHERE organisation_id = $1 AND $2 = ANY (members)",
        )
        .bind(&renamed.organisation_id)
        .bind(&renamed.old_key)
        .bind(&renamed.new_key)
        .execute(connection)
        .await?;
        Ok(())
    })
}
