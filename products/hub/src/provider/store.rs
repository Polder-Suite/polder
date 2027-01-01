//! The queries to make an account and to link an account at the provider to it.

use polder_core::{
    accounts::Permissions,
    auth::Actor,
    domain::{Key, Name},
    error::ApiError,
};
use sqlx::PgConnection;

use super::domain::Who;

/// Keeps the login as it is now, only to show it.
pub(super) async fn save_login(
    connection: &mut PgConnection,
    who: &Who,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE linked_accounts SET login = $3 WHERE provider = $1 AND subject = $2")
        .bind(&who.provider)
        .bind(&who.subject)
        .bind(&who.login)
        .execute(connection)
        .await?;
    Ok(())
}

/// Links this account to the person who was just signed in. Someone who was linked to
/// another provider is now linked to this one.
pub(super) async fn link(
    connection: &mut PgConnection,
    who: &Who,
    actor: &Actor,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO linked_accounts (provider, subject, person_id, login)
         SELECT $1, $2, id, $3 FROM people WHERE organisation_id = $4 AND key = $5
         ON CONFLICT (person_id) DO UPDATE
         SET provider = excluded.provider, subject = excluded.subject,
             login = excluded.login, used_at = now()",
    )
    .bind(&who.provider)
    .bind(&who.subject)
    .bind(&who.login)
    .bind(&actor.organisation_id)
    .bind(&actor.person_key)
    .execute(connection)
    .await?;
    Ok(())
}

/// Whether this person has an account at this provider, whichever it is.
pub(super) async fn is_linked(
    connection: &mut PgConnection,
    person_id: &str,
    provider: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM linked_accounts WHERE person_id = $1 AND provider = $2)",
    )
    .bind(person_id)
    .bind(provider)
    .fetch_one(connection)
    .await
}

/// Makes an account with these permissions. Returns false for someone who has one.
pub(super) async fn add_account(
    connection: &mut PgConnection,
    person_id: &str,
    permissions: &Permissions,
) -> Result<bool, sqlx::Error> {
    let added = sqlx::query(
        "INSERT INTO local_accounts (person_id, permissions) VALUES ($1, $2)
         ON CONFLICT (person_id) DO NOTHING",
    )
    .bind(person_id)
    .bind(permissions)
    .execute(connection)
    .await?;
    Ok(added.rows_affected() == 1)
}

pub(super) async fn permissions(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<Permissions, sqlx::Error> {
    sqlx::query_scalar("SELECT permissions FROM local_accounts WHERE person_id = $1")
        .bind(person_id)
        .fetch_one(connection)
        .await
}

/// Makes an account with all permissions, for someone who has none.
pub(super) async fn add_administrator(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO local_accounts (person_id) VALUES ($1)")
        .bind(person_id)
        .execute(connection)
        .await?;
    Ok(())
}

/// Of two who set up this server at once, the second waits here. Returns whether there is
/// an account already.
pub(super) async fn lock_setup(connection: &mut PgConnection) -> Result<bool, sqlx::Error> {
    sqlx::query("LOCK TABLE local_accounts IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *connection)
        .await?;
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM local_accounts)")
        .fetch_one(connection)
        .await
}

/// Of two who make an organisation with one name, the second waits here.
pub(super) async fn lock_names(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("LOCK TABLE organisations IN SHARE ROW EXCLUSIVE MODE")
        .execute(connection)
        .await?;
    Ok(())
}

pub(super) async fn is_name_taken(
    connection: &mut PgConnection,
    name: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM organisations WHERE lower(btrim(name)) = lower($1))",
    )
    .bind(name)
    .fetch_one(connection)
    .await
}

/// A name that is not taken, to suggest.
pub(super) async fn free_name(
    connection: &mut PgConnection,
    wanted: &str,
) -> Result<String, ApiError> {
    for number in 1..10_000 {
        let name = match number {
            1 => wanted.to_owned(),
            _ => format!("{wanted} {number}"),
        };
        if !is_name_taken(connection, &name).await? {
            return Ok(name);
        }
    }
    Err(ApiError::internal("no free name for an organisation"))
}

/// Returns the id of the person.
pub(super) async fn save_name(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &Key,
    name: &Name,
) -> Result<String, sqlx::Error> {
    sqlx::query_scalar(
        "UPDATE people SET name = $3 WHERE organisation_id = $1 AND key = $2 RETURNING id",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(name)
    .fetch_one(connection)
    .await
}
