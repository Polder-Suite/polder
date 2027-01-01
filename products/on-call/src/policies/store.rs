//! The queries on escalation policies and the services they handle.

use polder_core::{
    access::ChangeableWorkspace,
    auth::Actor,
    domain::{Key, Name},
};
use serde::Serialize;
use sqlx::{PgConnection, types::Json as Jsonb};

use super::{domain::Steps, escalation::Step};

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Listed {
    id: String,
    workspace: String,
    name: String,
    services: Vec<String>,
    default: bool,
    steps: Jsonb<Vec<Step>>,
}

#[derive(sqlx::FromRow)]
pub(super) struct Found {
    pub name: String,
    pub is_default: bool,
    pub steps: Jsonb<Vec<Step>>,
    pub version: i32,
    pub services: Vec<String>,
    /// The key of the workspace.
    pub workspace: String,
    pub workspace_id: String,
}

/// What a change needs to know about the policy as it is.
#[derive(sqlx::FromRow)]
pub(super) struct Current {
    pub version: i32,
    pub workspace_id: String,
    /// The key of the workspace.
    pub workspace: String,
    pub steps: Jsonb<Vec<Step>>,
}

/// The policy that handles a service.
#[derive(sqlx::FromRow)]
pub(crate) struct Handling {
    pub id: String,
    pub steps: Jsonb<Vec<Step>>,
    /// The key of its workspace.
    pub workspace: String,
}

/// Those that the actor can see.
pub(super) async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: Option<&str>,
) -> Result<Vec<Listed>, sqlx::Error> {
    sqlx::query_as(
        r#"SELECT p.id, w.key AS workspace, p.name, is_default AS "default", steps, ARRAY(
            SELECT service FROM service_policies s
            WHERE s.organisation_id = p.organisation_id AND s.policy_id = p.id ORDER BY service
           ) AS services
           FROM escalation_policies p JOIN workspaces w ON w.id = p.workspace_id
           WHERE p.organisation_id = $1 AND ($2::text IS NULL OR p.workspace_id = $2)
             AND ($3::text[] IS NULL OR p.workspace_id = ANY($3))
           ORDER BY p.id"#,
    )
    .bind(&actor.organisation_id)
    .bind(workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// Only one that the actor can see.
pub(super) async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
) -> Result<Option<Found>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.name, is_default, steps, p.version, ARRAY(
            SELECT service FROM service_policies s
            WHERE s.organisation_id = p.organisation_id AND s.policy_id = p.id ORDER BY service
           ) AS services, w.key AS workspace, w.id AS workspace_id
         FROM escalation_policies p JOIN workspaces w ON w.id = p.workspace_id
         WHERE p.organisation_id = $1 AND p.id = $2
           AND ($3::text[] IS NULL OR p.workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await
}

/// Also one that the actor cannot see, so ask that first.
pub(super) async fn current(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &Key,
) -> Result<Option<Current>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.version, w.id AS workspace_id, w.key AS workspace, p.steps
         FROM escalation_policies p JOIN workspaces w ON w.id = p.workspace_id
         WHERE p.organisation_id = $1 AND p.id = $2",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .fetch_optional(connection)
    .await
}

/// Makes room for a new default. The one of this workspace, which whoever may change
/// this one may change too.
pub(super) async fn end_other_default(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    id: &Key,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE escalation_policies SET is_default = false, version = version + 1
         WHERE organisation_id = $1 AND workspace_id = $3 AND is_default AND id <> $2",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(workspace.id())
    .execute(connection)
    .await?;
    Ok(())
}

/// Adds or changes a policy, and returns its version.
pub(super) async fn save(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    id: &Key,
    name: &Name,
    steps: &Steps,
    is_default: bool,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO escalation_policies AS p
            (organisation_id, id, name, steps, is_default, workspace_id)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (organisation_id, id) DO UPDATE
         SET name = excluded.name, steps = excluded.steps, is_default = excluded.is_default,
             workspace_id = excluded.workspace_id, version = p.version + 1
         RETURNING version",
    )
    .bind(&actor.organisation_id)
    .bind(id)
    .bind(name)
    .bind(Jsonb(steps))
    .bind(is_default)
    .bind(workspace.id())
    .fetch_one(connection)
    .await
}

/// One of these services that another policy of the workspace handles, and that policy.
pub(super) async fn handled_by_another(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    id: &Key,
    services: &[Key],
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT service, policy_id FROM service_policies
         WHERE organisation_id = $1 AND workspace_id = $2 AND service = ANY($3)
           AND policy_id <> $4 LIMIT 1",
    )
    .bind(&actor.organisation_id)
    .bind(workspace.id())
    .bind(services)
    .bind(id)
    .fetch_optional(connection)
    .await
}

/// Replaces the services that the policy handles.
pub(super) async fn save_services(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    id: &Key,
    services: &[Key],
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM service_policies WHERE organisation_id = $1 AND policy_id = $2")
        .bind(&actor.organisation_id)
        .bind(id)
        .execute(&mut *connection)
        .await?;
    sqlx::query(
        "INSERT INTO service_policies (organisation_id, service, policy_id, workspace_id)
         SELECT $1, service, $3, $4 FROM unnest($2::text[]) AS service",
    )
    .bind(&actor.organisation_id)
    .bind(services)
    .bind(id)
    .bind(workspace.id())
    .execute(connection)
    .await?;
    Ok(())
}

/// The policies that page a schedule, each with the id of its workspace. Also those that
/// the actor cannot see.
pub(crate) async fn using_schedule(
    connection: &mut PgConnection,
    actor: &Actor,
    schedule: &Key,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id, p.workspace_id FROM escalation_policies p
         WHERE p.organisation_id = $1 AND EXISTS
            (SELECT 1 FROM jsonb_array_elements(p.steps) AS step WHERE step ->> 'schedule' = $2)
         ORDER BY p.id",
    )
    .bind(&actor.organisation_id)
    .bind(schedule)
    .fetch_all(connection)
    .await
}

/// The policy of a workspace that names the service, or else its default. Never one of
/// another workspace.
pub(crate) async fn route(
    connection: &mut PgConnection,
    organisation_id: &str,
    service: &str,
    workspace_id: &str,
) -> Result<Option<Handling>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id, p.steps, w.key AS workspace FROM escalation_policies p
         JOIN workspaces w ON w.id = p.workspace_id
         LEFT JOIN service_policies s
            ON s.organisation_id = p.organisation_id AND s.policy_id = p.id AND s.service = $2
         WHERE p.organisation_id = $1 AND p.workspace_id = $3
           AND (s.service IS NOT NULL OR p.is_default)
         ORDER BY s.service IS NULL LIMIT 1",
    )
    .bind(organisation_id)
    .bind(service)
    .bind(workspace_id)
    .fetch_optional(connection)
    .await
}
