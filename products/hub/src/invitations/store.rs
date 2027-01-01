//! The queries on links and the workspaces that they are for.

use chrono::{DateTime, Utc};
use polder_core::{
    accounts::{Manager, Permissions, covers, more_than_you_have},
    auth::{self, Actor},
    error::ApiError,
    workspaces::Workspace,
};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};

use super::domain::LinkHash;

const LINK_DAYS: i32 = 7;

/// The person an invitation is for.
#[derive(sqlx::FromRow)]
pub(super) struct Target {
    pub person_id: String,
    pub has_account: bool,
    account_permissions: Permissions,
    pub is_linked: bool,
    pub has_link: bool,
    link_permissions: Permissions,
}

/// Refuses a person who has, or is invited with, more permissions than the manager.
pub(super) async fn find_target(
    connection: &mut PgConnection,
    actor: &Actor,
    manager: &Manager,
    key: &str,
    provider: &str,
) -> Result<Target, ApiError> {
    let target: Option<Target> = sqlx::query_as(
        "SELECT p.id AS person_id, a.person_id IS NOT NULL AS has_account,
            a.permissions AS account_permissions,
            EXISTS (SELECT 1 FROM linked_accounts g
                WHERE g.person_id = p.id AND g.provider = $3) AS is_linked,
            l.person_id IS NOT NULL AS has_link, l.permissions AS link_permissions
         FROM people p
         LEFT JOIN local_accounts a ON a.person_id = p.id
         LEFT JOIN sign_in_links l ON l.person_id = p.id AND l.expires_at > now()
         WHERE p.organisation_id = $1 AND p.key = $2 AND p.deleted_at IS NULL",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(provider)
    .fetch_optional(connection)
    .await?;
    let target = target.ok_or_else(|| {
        ApiError::not_found(
            format!("There is no person {key:?}"),
            "Look up the key with GET /v1/people",
        )
    })?;
    let account_is_covered =
        !target.has_account || covers(&manager.permissions, &target.account_permissions);
    let link_is_covered =
        !target.has_link || covers(&manager.permissions, &target.link_permissions);
    if account_is_covered && link_is_covered {
        Ok(target)
    } else {
        Err(more_than_you_have())
    }
}

/// A new link for this person, in place of the one they had. Returns when it ends.
pub(super) async fn save(
    connection: &mut PgConnection,
    target: &Target,
    secret: &str,
    permissions: &Permissions,
    made_by: &Manager,
) -> Result<DateTime<Utc>, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO sign_in_links (person_id, hash, permissions, made_by, expires_at)
         VALUES ($1, $2, $3, $4, now() + make_interval(days => $5))
         ON CONFLICT (person_id) DO UPDATE
         SET hash = excluded.hash,
             permissions = excluded.permissions, made_by = excluded.made_by,
             expires_at = excluded.expires_at
         RETURNING expires_at",
    )
    .bind(&target.person_id)
    .bind(auth::hash(secret))
    .bind(permissions)
    .bind(&made_by.person_id)
    .bind(LINK_DAYS)
    .fetch_one(connection)
    .await
}

/// The workspaces that the link of this person is for, in place of those it had.
pub(super) async fn save_workspaces(
    connection: &mut PgConnection,
    organisation_id: &str,
    target: &Target,
    workspaces: &[Workspace],
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM invitation_workspaces WHERE person_id = $1")
        .bind(&target.person_id)
        .execute(&mut *connection)
        .await?;
    for workspace in workspaces {
        sqlx::query(
            "INSERT INTO invitation_workspaces (person_id, organisation_id, workspace_id)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(&target.person_id)
        .bind(organisation_id)
        .bind(&workspace.id)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

pub(super) async fn withdraw(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sign_in_links WHERE person_id = $1")
        .bind(person_id)
        .execute(connection)
        .await?;
    Ok(())
}

/// The links that this person made.
pub(crate) async fn end_made_by(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sign_in_links WHERE made_by = $1")
        .bind(person_id)
        .execute(connection)
        .await?;
    Ok(())
}

/// The link for this person and those that they made.
pub(crate) async fn end_for_and_made_by(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sign_in_links WHERE person_id = $1 OR made_by = $1")
        .bind(person_id)
        .execute(connection)
        .await?;
    Ok(())
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Unlinked {
    key: String,
}

pub(super) async fn unlinked(
    pool: &PgPool,
    organisation_id: &str,
    provider: &str,
) -> Result<Vec<Unlinked>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.key FROM people p
         JOIN local_accounts a ON a.person_id = p.id
         WHERE p.organisation_id = $1
           AND NOT EXISTS (SELECT 1 FROM linked_accounts g
                           WHERE g.person_id = p.id AND g.provider = $2)
         ORDER BY p.key",
    )
    .bind(organisation_id)
    .bind(provider)
    .fetch_all(pool)
    .await
}

/// What someone sees who opens a link.
#[derive(sqlx::FromRow)]
pub(super) struct Link {
    pub organisation: String,
    pub key: String,
    pub name: String,
    pub expires_at: DateTime<Utc>,
}

pub(super) async fn look_up(pool: &PgPool, secret: &str) -> Result<Option<Link>, sqlx::Error> {
    sqlx::query_as(
        "SELECT o.name AS organisation, p.key, p.name, l.expires_at
         FROM sign_in_links l
         JOIN people p ON p.id = l.person_id
         JOIN organisations o ON o.id = p.organisation_id
         WHERE l.hash = $1 AND l.expires_at > now()",
    )
    .bind(auth::hash(secret))
    .fetch_optional(pool)
    .await
}

/// An open invitation.
#[derive(sqlx::FromRow)]
pub(crate) struct Invitation {
    pub organisation_id: String,
    pub person_id: String,
    pub key: String,
}

pub(crate) async fn find_open(
    connection: &mut PgConnection,
    hash: &LinkHash,
) -> Result<Option<Invitation>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.organisation_id, p.id AS person_id, p.key FROM sign_in_links l
         JOIN people p ON p.id = l.person_id
         WHERE encode(l.hash, 'hex') = $1 AND l.expires_at > now()",
    )
    .bind(hash)
    .fetch_optional(connection)
    .await
}

/// The ids of the workspaces that this person is invited to. Read them before [`use_up`],
/// which takes them with the link.
pub(crate) async fn invited_to(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT workspace_id FROM invitation_workspaces WHERE person_id = $1")
        .bind(person_id)
        .fetch_all(connection)
        .await
}

/// Of two uses at once, only one finds the link to delete. By its hash, because it can
/// be replaced or withdrawn while this waits for the lock on the organisation. Returns
/// the permissions of the link, or nothing when it does not work anymore.
pub(crate) async fn use_up(
    connection: &mut PgConnection,
    person_id: &str,
    hash: &LinkHash,
) -> Result<Option<Permissions>, sqlx::Error> {
    sqlx::query_scalar(
        "DELETE FROM sign_in_links
         WHERE person_id = $1 AND encode(hash, 'hex') = $2 AND expires_at > now()
         RETURNING permissions",
    )
    .bind(person_id)
    .bind(hash)
    .fetch_optional(connection)
    .await
}
