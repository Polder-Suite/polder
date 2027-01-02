//! The queries on who an account at the sign-in provider is in which organisation.

use polder_core::{
    accounts::{self, Permissions},
    auth::Actor,
    domain::Name,
    error::ApiError,
    sign_in::{self, Account, SignIn},
};
use serde::Serialize;
use sqlx::PgConnection;

fn no_access() -> ApiError {
    ApiError::forbidden(
        "no_access",
        "You have no access to this Hub",
        "Ask someone who manages accounts here to give you access",
    )
}

/// Take this before the lock on an organisation, so that sign-ins do not wait for each other
/// in a circle.
pub(crate) async fn lock_accounts(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("LOCK TABLE linked_accounts IN SHARE ROW EXCLUSIVE MODE")
        .execute(connection)
        .await?;
    Ok(())
}

/// The person of this account who signed in last and still may, or nothing when the
/// account is new here. An account that may not sign in anywhere is refused.
pub(crate) async fn last_used(
    connection: &mut PgConnection,
    provider: &str,
    subject: &str,
) -> Result<Option<String>, ApiError> {
    let found: Option<Option<String>> = sqlx::query_scalar(
        "SELECT a.person_id FROM linked_accounts g
         LEFT JOIN local_accounts a ON a.person_id = g.person_id
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = a.person_id)
         WHERE g.provider = $1 AND g.subject = $2
         ORDER BY a.person_id IS NULL, g.used_at DESC LIMIT 1",
    )
    .bind(provider)
    .bind(subject)
    .fetch_optional(connection)
    .await?;
    match found {
        Some(None) => Err(no_access()),
        found => Ok(found.flatten()),
    }
}

/// The person of this account in this organisation, also when they are blocked.
pub(crate) async fn person_in(
    connection: &mut PgConnection,
    provider: &str,
    subject: &str,
    organisation_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT p.id FROM linked_accounts g JOIN people p ON p.id = g.person_id
         WHERE g.provider = $1 AND g.subject = $2 AND p.organisation_id = $3",
    )
    .bind(provider)
    .bind(subject)
    .bind(organisation_id)
    .fetch_optional(connection)
    .await
}

/// A new session for this person, who has a linked account. The caller holds
/// [`lock_accounts`].
pub(crate) async fn enter(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    person_id: &str,
) -> Result<(Actor, String), ApiError> {
    let (organisation_id, key): (String, String) =
        sqlx::query_as("SELECT organisation_id, key FROM people WHERE id = $1")
            .bind(person_id)
            .fetch_one(&mut *connection)
            .await?;
    // So that nobody blocks them in the meantime.
    accounts::lock(connection, &organisation_id).await?;
    let permissions: Option<Permissions> = sqlx::query_scalar(
        "SELECT permissions FROM local_accounts a WHERE person_id = $1
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = a.person_id)",
    )
    .bind(person_id)
    .fetch_optional(&mut *connection)
    .await?;
    let account = Account {
        person_id: person_id.to_owned(),
        organisation_id,
        permissions: permissions.ok_or_else(no_access)?,
    };
    sqlx::query("UPDATE linked_accounts SET used_at = now() WHERE person_id = $1")
        .bind(person_id)
        .execute(&mut *connection)
        .await?;
    Ok(sign_in::start_session(connection, sign_in, account, &key).await?)
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Organisation {
    pub name: String,
    /// The one of this session.
    current: bool,
    #[serde(skip)]
    pub person_id: String,
}

/// Where the person of this session can sign in with the same account at the provider.
pub(super) async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
) -> Result<Vec<Organisation>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT o.name, o.id = me.organisation_id AS current, p.id AS person_id
         FROM people me
         JOIN linked_accounts mine ON mine.person_id = me.id
         JOIN linked_accounts g ON g.provider = mine.provider AND g.subject = mine.subject
         JOIN people p ON p.id = g.person_id
         JOIN local_accounts a ON a.person_id = p.id
         JOIN organisations o ON o.id = p.organisation_id
         WHERE me.organisation_id = $1 AND me.key = $2
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = p.id)
         ORDER BY o.name",
    )
    .bind(&actor.organisation_id)
    .bind(actor.person()?)
    .fetch_all(connection)
    .await?)
}

/// Returns false when another organisation has the name, whatever its capitals.
pub(super) async fn rename(
    connection: &mut PgConnection,
    organisation_id: &str,
    name: &Name,
) -> Result<bool, sqlx::Error> {
    // As at sign-up: of two who want one name, the second waits here.
    sqlx::query("LOCK TABLE organisations IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *connection)
        .await?;
    let renamed = sqlx::query(
        "UPDATE organisations SET name = $2 WHERE id = $1 AND NOT EXISTS
            (SELECT 1 FROM organisations WHERE id <> $1 AND lower(btrim(name)) = lower($2))",
    )
    .bind(organisation_id)
    .bind(name)
    .execute(connection)
    .await?;
    Ok(renamed.rows_affected() == 1)
}

pub(super) async fn end_session(
    connection: &mut PgConnection,
    actor: &Actor,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE tokens SET revoked_at = now() WHERE id = $1")
        .bind(&actor.token_id)
        .execute(connection)
        .await?;
    Ok(())
}
