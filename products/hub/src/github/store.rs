//! The queries to make an account and to link a GitHub account to it.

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
    sqlx::query("UPDATE github_accounts SET login = $2 WHERE github_id = $1")
        .bind(who.id)
        .bind(&who.login)
        .execute(connection)
        .await?;
    Ok(())
}

/// Links this GitHub account to the person who was just signed in.
pub(super) async fn link(
    connection: &mut PgConnection,
    who: &Who,
    actor: &Actor,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO github_accounts (github_id, person_id, login)
         SELECT $1, id, $2 FROM people WHERE organisation_id = $3 AND key = $4",
    )
    .bind(who.id)
    .bind(&who.login)
    .bind(&actor.organisation_id)
    .bind(&actor.person_key)
    .execute(connection)
    .await?;
    Ok(())
}

/// Whether this person has a GitHub account, whichever it is.
pub(super) async fn is_linked(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM github_accounts WHERE person_id = $1)")
        .bind(person_id)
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
