//! What Hub forgets about a person or an organisation, next to what every product does.

use polder_core::erasure::{Erasing, Erasure, Renamed};
use sqlx::PgConnection;

pub(crate) const ERASURE: Erasure = Erasure {
    organisation,
    person,
};

fn organisation<'a>(connection: &'a mut PgConnection, id: &'a str) -> Erasing<'a> {
    Box::pin(async move {
        for statement in [
            "DELETE FROM github_accounts WHERE person_id IN
                (SELECT id FROM people WHERE organisation_id = $1)",
            "DELETE FROM sign_in_codes WHERE person_id IN
                (SELECT id FROM people WHERE organisation_id = $1)",
            "DELETE FROM blocked_people WHERE person_id IN
                (SELECT id FROM people WHERE organisation_id = $1)",
            "DELETE FROM terms_acceptances WHERE person_id IN
                (SELECT id FROM people WHERE organisation_id = $1)",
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
            "DELETE FROM github_accounts WHERE person_id = $1",
            "DELETE FROM sign_in_codes WHERE person_id = $1",
            "DELETE FROM blocked_people WHERE person_id = $1",
            "DELETE FROM terms_acceptances WHERE person_id = $1",
        ] {
            sqlx::query(statement)
                .bind(&renamed.person_id)
                .execute(&mut *connection)
                .await?;
        }
        Ok(())
    })
}
