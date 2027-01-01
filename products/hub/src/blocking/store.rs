//! The queries on who is blocked.

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Blocked {
    key: String,
    blocked_at: DateTime<Utc>,
}

pub(super) async fn list(
    pool: &PgPool,
    organisation_id: &str,
) -> Result<Vec<Blocked>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.key, b.blocked_at
         FROM blocked_people b
         JOIN people p ON p.id = b.person_id
         WHERE p.organisation_id = $1
         ORDER BY p.key",
    )
    .bind(organisation_id)
    .fetch_all(pool)
    .await
}

pub(super) async fn add(
    connection: &mut PgConnection,
    person_id: &str,
    blocked_by: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO blocked_people (person_id, blocked_by)
         VALUES ($1, $2)
         ON CONFLICT (person_id) DO NOTHING",
    )
    .bind(person_id)
    .bind(blocked_by)
    .execute(connection)
    .await?;
    Ok(())
}

/// Whether they were blocked.
pub(super) async fn remove(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<bool, sqlx::Error> {
    let removed = sqlx::query("DELETE FROM blocked_people WHERE person_id = $1")
        .bind(person_id)
        .execute(connection)
        .await?
        .rows_affected();
    Ok(removed > 0)
}

/// Ends sessions and revokes personal and agent tokens. Service tokens have no person_key.
/// Returns how many of them were no session.
pub(super) async fn revoke_tokens(
    connection: &mut PgConnection,
    organisation_id: &str,
    person_key: &str,
) -> Result<usize, sqlx::Error> {
    let revoked: Vec<bool> = sqlx::query_scalar(
        "UPDATE tokens SET revoked_at = now()
         WHERE organisation_id = $1 AND person_key = $2 AND revoked_at IS NULL
         RETURNING is_session",
    )
    .bind(organisation_id)
    .bind(person_key)
    .fetch_all(connection)
    .await?;
    Ok(revoked.iter().filter(|is_session| !**is_session).count())
}

pub(crate) async fn is_blocked(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM blocked_people WHERE person_id = $1)")
        .bind(person_id)
        .fetch_one(connection)
        .await
}
