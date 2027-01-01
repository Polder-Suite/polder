//! The queries on codes, for someone who is on the way back to a product.

use polder_core::auth::{self, Actor};
use sqlx::{PgConnection, PgPool};

use super::domain::{CODE_SECONDS, Challenge, Echo};

/// What a code is for.
pub(super) struct NewCode<'a> {
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub challenge: &'a Challenge,
    pub nonce: &'a Echo,
}

pub(super) async fn forget_old(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sign_in_codes WHERE expires_at < now()")
        .execute(connection)
        .await?;
    Ok(())
}

/// Returns false for someone who is blocked.
pub(super) async fn add(
    connection: &mut PgConnection,
    actor: &Actor,
    person_key: &str,
    code: &str,
    new: &NewCode<'_>,
) -> Result<bool, sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO sign_in_codes
            (hash, client_id, person_id, redirect_uri, challenge, nonce, expires_at)
         SELECT $1, $2, p.id, $5, $6, $7, now() + make_interval(secs => $8)
         FROM people p
         WHERE p.organisation_id = $3 AND p.key = $4
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = p.id)",
    )
    .bind(auth::hash(code))
    .bind(new.client_id)
    .bind(&actor.organisation_id)
    .bind(person_key)
    .bind(new.redirect_uri)
    .bind(new.challenge)
    .bind(new.nonce)
    .bind(CODE_SECONDS)
    .execute(connection)
    .await?
    .rows_affected();
    Ok(inserted > 0)
}

#[derive(sqlx::FromRow)]
pub(super) struct Code {
    pub person_id: String,
    pub redirect_uri: String,
    pub challenge: Challenge,
    pub nonce: Echo,
    pub is_fresh: bool,
}

/// On its own, so that a code works once, also when the rest is wrong. The code of
/// another product stays, because this one has no say about it.
pub(super) async fn take(
    pool: &PgPool,
    code: &str,
    client_id: &str,
) -> Result<Option<Code>, sqlx::Error> {
    sqlx::query_as(
        "DELETE FROM sign_in_codes WHERE hash = $1 AND client_id = $2
         RETURNING person_id, redirect_uri, challenge, nonce, expires_at > now() AS is_fresh",
    )
    .bind(auth::hash(code))
    .bind(client_id)
    .fetch_optional(pool)
    .await
}

/// Nobody can sign in to a product with a code of this person anymore.
pub(crate) async fn end_codes(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sign_in_codes WHERE person_id = $1")
        .bind(person_id)
        .execute(connection)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
pub(super) struct Person {
    pub key: String,
    pub name: String,
    pub organisation_id: String,
    pub organisation: String,
    pub is_admin: bool,
}

/// Nothing for someone who is blocked or has no account anymore.
pub(super) async fn find_person(
    pool: &PgPool,
    person_id: &str,
) -> Result<Option<Person>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.key, p.name, o.id AS organisation_id, o.name AS organisation,
            a.permissions IS NULL OR 'accounts:write' = ANY (a.permissions) AS is_admin
         FROM people p
         JOIN local_accounts a ON a.person_id = p.id
         JOIN organisations o ON o.id = p.organisation_id
         WHERE p.id = $1
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = p.id)",
    )
    .bind(person_id)
    .fetch_optional(pool)
    .await
}
