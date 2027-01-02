//! The queries on workspaces and their members. What is saved comes from
//! [`super::domain`], and the right to save it from [`super::manage`].

use polder_core::{auth::Actor, id};
use serde::Serialize;
use sqlx::PgConnection;

use super::{
    domain::Details,
    manage::{Managed, Saveable},
};
use crate::roles::Role;

pub(super) async fn is_workspace_admin(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM workspace_members m
         JOIN people p ON p.id = m.subject AND p.organisation_id = m.organisation_id
         WHERE m.workspace_id = $1 AND m.role = 'admin'
           AND p.organisation_id = $2 AND p.key = $3)",
    )
    .bind(workspace_id)
    .bind(&actor.organisation_id)
    .bind(&actor.person_key)
    .fetch_one(connection)
    .await
}

/// Whether this workspace is new, while the organisation already has `most` of them.
pub(super) async fn is_one_too_many(
    connection: &mut PgConnection,
    workspace: &Saveable<'_>,
    most: i64,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT count(*) >= $3 AND count(*) FILTER (WHERE key = $2) = 0
         FROM workspaces WHERE organisation_id = $1",
    )
    .bind(workspace.organisation_id())
    .bind(workspace.key())
    .bind(most)
    .fetch_one(connection)
    .await
}

/// Makes a workspace, or changes one. Returns whether it is new.
pub(super) async fn save(
    connection: &mut PgConnection,
    workspace: &Saveable<'_>,
    details: &Details,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO workspaces AS w (id, organisation_id, key, name, is_private)
         VALUES ($1, $2, $3, $4, coalesce($5, false))
         ON CONFLICT (organisation_id, key)
         DO UPDATE SET name = excluded.name, is_private = coalesce($5, w.is_private),
             version = w.version + 1
         RETURNING xmax = 0",
    )
    .bind(id::new("wsk"))
    .bind(workspace.organisation_id())
    .bind(workspace.key())
    .bind(&details.name)
    .bind(details.private)
    .fetch_one(connection)
    .await
}

/// Makes this person the admin of a workspace that is new.
pub(super) async fn add_first_admin(
    connection: &mut PgConnection,
    workspace: &Saveable<'_>,
    person_key: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
         SELECT w.organisation_id, w.id, p.id, 'admin' FROM workspaces w
         JOIN people p ON p.organisation_id = w.organisation_id AND p.key = $3
         WHERE w.organisation_id = $1 AND w.key = $2",
    )
    .bind(workspace.organisation_id())
    .bind(workspace.key())
    .bind(person_key)
    .execute(connection)
    .await?;
    Ok(())
}

/// Like [`polder_core::workspaces::Workspace`], for one that was made in this request.
#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Saved {
    key: String,
    name: String,
    archived: bool,
    private: bool,
    #[sqlx(skip)]
    can_change: CanChange,
}

/// Whoever saves a workspace may change what is in it.
#[derive(Serialize)]
#[serde(transparent)]
struct CanChange(bool);

impl Default for CanChange {
    fn default() -> Self {
        Self(true)
    }
}

pub(super) async fn read_saved(
    connection: &mut PgConnection,
    workspace: &Saveable<'_>,
) -> Result<Saved, sqlx::Error> {
    sqlx::query_as(
        "SELECT key, name, archived_at IS NOT NULL AS archived, is_private AS private
         FROM workspaces WHERE organisation_id = $1 AND key = $2",
    )
    .bind(workspace.organisation_id())
    .bind(workspace.key())
    .fetch_one(connection)
    .await
}

/// Whether there is another workspace that is not archived.
pub(super) async fn has_other_open(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM workspaces
         WHERE organisation_id = $1 AND id <> $2 AND archived_at IS NULL)",
    )
    .bind(organisation_id)
    .bind(workspace_id)
    .fetch_one(connection)
    .await
}

pub(super) async fn set_archived(
    connection: &mut PgConnection,
    organisation_id: &str,
    managed: &Managed,
    archived: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE workspaces SET archived_at = CASE WHEN $3 THEN now() END, version = version + 1
         WHERE organisation_id = $1 AND id = $2",
    )
    .bind(organisation_id)
    .bind(&managed.workspace().id)
    .bind(archived)
    .execute(connection)
    .await?;
    Ok(())
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Member {
    key: String,
    name: String,
    role: String,
}

pub(super) async fn members(
    connection: &mut PgConnection,
    workspace_id: &str,
) -> Result<Vec<Member>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.key, p.name, m.role FROM workspace_members m
         JOIN people p ON p.id = m.subject AND p.organisation_id = m.organisation_id
         WHERE m.workspace_id = $1
         ORDER BY lower(p.name), p.key",
    )
    .bind(workspace_id)
    .fetch_all(connection)
    .await
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Other {
    key: String,
    name: String,
}

/// Who could be added to a workspace.
pub(super) async fn others(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace_id: &str,
) -> Result<Vec<Other>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.key, p.name FROM people p
         WHERE p.organisation_id = $1 AND p.deleted_at IS NULL AND NOT EXISTS
            (SELECT 1 FROM workspace_members m
             WHERE m.workspace_id = $2 AND m.subject = p.id)
         ORDER BY lower(p.name), p.key",
    )
    .bind(organisation_id)
    .bind(workspace_id)
    .fetch_all(connection)
    .await
}

/// The id of the person with this key.
pub(super) async fn find_person(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM people
         WHERE organisation_id = $1 AND key = $2 AND deleted_at IS NULL",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_optional(connection)
    .await
}

pub(super) async fn save_member(
    connection: &mut PgConnection,
    organisation_id: &str,
    managed: &Managed,
    person_id: &str,
    role: Role,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (workspace_id, subject) DO UPDATE SET role = excluded.role",
    )
    .bind(organisation_id)
    .bind(&managed.workspace().id)
    .bind(person_id)
    .bind(role.as_str())
    .execute(connection)
    .await?;
    Ok(())
}

/// Whether they were a member.
pub(super) async fn remove_member(
    connection: &mut PgConnection,
    managed: &Managed,
    person_id: &str,
) -> Result<bool, sqlx::Error> {
    let removed =
        sqlx::query("DELETE FROM workspace_members WHERE workspace_id = $1 AND subject = $2")
            .bind(&managed.workspace().id)
            .bind(person_id)
            .execute(connection)
            .await?
            .rows_affected();
    Ok(removed > 0)
}

/// For someone who accepted an invitation to these workspaces.
pub(crate) async fn add_member_of(
    connection: &mut PgConnection,
    organisation_id: &str,
    person_id: &str,
    workspace_ids: &[String],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
         SELECT $1, id, $2, 'member' FROM unnest($3::text[]) AS id
         ON CONFLICT DO NOTHING",
    )
    .bind(organisation_id)
    .bind(person_id)
    .bind(workspace_ids)
    .execute(connection)
    .await?;
    Ok(())
}

/// For the first administrator of an organisation.
pub(crate) async fn add_admin_of_all(
    connection: &mut PgConnection,
    organisation_id: &str,
    person_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
         SELECT organisation_id, id, $2, 'admin' FROM workspaces WHERE organisation_id = $1
         ON CONFLICT (workspace_id, subject) DO UPDATE SET role = 'admin'",
    )
    .bind(organisation_id)
    .bind(person_id)
    .execute(connection)
    .await?;
    Ok(())
}
