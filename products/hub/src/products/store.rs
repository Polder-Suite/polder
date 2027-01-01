//! What the products get to know about people.

use serde::Serialize;
use sqlx::{PgConnection, PgPool};

/// Never more than these fields.
#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Person {
    subject: String,
    key: String,
    name: String,
    organisation_id: String,
    blocked: bool,
    deleted: bool,
}

pub(super) async fn people(pool: &PgPool) -> Result<Vec<Person>, sqlx::Error> {
    sqlx::query_as(
        // A deleted one counts as blocked for a product that does not know deleting.
        "SELECT p.id AS subject, p.key, p.name, p.organisation_id,
            b.person_id IS NOT NULL OR p.deleted_at IS NOT NULL AS blocked,
            p.deleted_at IS NOT NULL AS deleted
         FROM people p
         LEFT JOIN blocked_people b ON b.person_id = p.id
         ORDER BY p.name, p.key",
    )
    .fetch_all(pool)
    .await
}

pub(super) async fn deleted_organisations(pool: &PgPool) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM deleted_organisations")
        .fetch_all(pool)
        .await
}

/// Whether there is a person with this id who did not delete their account.
pub(super) async fn is_known(
    connection: &mut PgConnection,
    subject: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM people WHERE id = $1 AND deleted_at IS NULL)")
        .bind(subject)
        .fetch_one(connection)
        .await
}
