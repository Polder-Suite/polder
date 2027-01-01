//! The queries on roles, which are in the permissions of an account.

use polder_core::{accounts::Permissions, error::ApiError};
use sqlx::{PgConnection, PgPool};

use super::domain::Role;

/// The key and permissions of everybody with an account.
pub(super) async fn list(
    pool: &PgPool,
    organisation_id: &str,
) -> Result<Vec<(String, Permissions)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.key, a.permissions FROM people p
         JOIN local_accounts a ON a.person_id = p.id
         WHERE p.organisation_id = $1
         ORDER BY p.key",
    )
    .bind(organisation_id)
    .fetch_all(pool)
    .await
}

pub(super) async fn save(
    connection: &mut PgConnection,
    person_id: &str,
    role: Role,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE local_accounts SET permissions = $2 WHERE person_id = $1")
        .bind(person_id)
        .bind(role.permissions())
        .execute(connection)
        .await?;
    Ok(())
}

/// Refuses to block or demote the last admin. `permissions` are what the person has.
/// The caller holds the lock on the organisation.
pub(crate) async fn check_admin_stays(
    connection: &mut PgConnection,
    organisation_id: &str,
    person_id: &str,
    permissions: &Permissions,
) -> Result<(), ApiError> {
    if Role::of(permissions) != Role::Admin {
        return Ok(());
    }
    // Someone with all permissions is only replaced by someone who has them too.
    let another_stays: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM local_accounts a
            JOIN people p ON p.id = a.person_id
            -- Without a linked account they cannot sign in.
            JOIN linked_accounts g ON g.person_id = p.id
            LEFT JOIN blocked_people b ON b.person_id = p.id
            WHERE p.organisation_id = $1 AND p.id <> $2 AND b.person_id IS NULL
              AND (a.permissions IS NULL OR ($3 AND 'accounts:write' = ANY (a.permissions))))",
    )
    .bind(organisation_id)
    .bind(person_id)
    .bind(permissions.is_some())
    .fetch_one(connection)
    .await?;
    if another_stays {
        Ok(())
    } else {
        Err(ApiError::conflict(
            "last_account",
            "Nobody else can manage all accounts",
            "Make someone else an admin first",
        ))
    }
}
