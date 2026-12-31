use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use polder_core::{
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, Query, check_key, check_version, etag},
    people::check_people,
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, types::Json as Jsonb};

use super::{on_call::schedule_ids, schedules};
use crate::escalation::{Step, Target};

const LONGEST_WAIT_MINUTES: u32 = 7 * 24 * 60;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// The key of a workspace. Left out keeps it where it is, or for a new one is the
    /// only workspace.
    workspace: Option<String>,
    name: String,
    /// Events for these services use this policy.
    #[serde(default)]
    services: Vec<String>,
    /// Handles every service without a policy. Takes over from the previous default.
    #[serde(default)]
    default: bool,
    steps: Vec<Step>,
}

#[derive(Serialize, sqlx::FromRow)]
struct Listed {
    id: String,
    workspace: String,
    name: String,
    services: Vec<String>,
    default: bool,
    steps: Jsonb<Vec<Step>>,
}

#[derive(Deserialize)]
pub struct InWorkspace {
    /// The key of a workspace.
    workspace: Option<String>,
}

pub async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(query): Query<InWorkspace>,
) -> Result<Json<Value>, ApiError> {
    actor.require("policies:read")?;
    let mut connection = pool.acquire().await?;
    let asked = query.workspace.as_deref();
    let workspace = workspaces::filter(&mut connection, &actor, asked).await?;
    let mut policies: Vec<Listed> = sqlx::query_as(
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
    .bind(workspace)
    .bind(actor.readable())
    .fetch_all(&mut *connection)
    .await?;
    let ids: Vec<String> = policies
        .iter()
        .flat_map(|policy| schedule_ids(&policy.steps.0))
        .collect();
    let hidden = schedules::hidden(&mut connection, &actor, &ids).await?;
    for policy in &mut policies {
        policy
            .steps
            .0
            .retain(|step| !step.target.is_one_of(&hidden));
    }
    Ok(Json(json!({ "items": policies, "next_cursor": null })))
}

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("policies:read")?;
    type Found = (String, bool, Jsonb<Vec<Step>>, i32, Vec<String>, String);
    let (name, default, steps, version, services, workspace): Found =
        sqlx::query_as(
            "SELECT p.name, is_default, steps, p.version, ARRAY(
                SELECT service FROM service_policies s
                WHERE s.organisation_id = p.organisation_id AND s.policy_id = p.id ORDER BY service),
                w.key
             FROM escalation_policies p JOIN workspaces w ON w.id = p.workspace_id
             WHERE p.organisation_id = $1 AND p.id = $2
               AND ($3::text[] IS NULL OR p.workspace_id = ANY($3))",
        )
        .bind(&actor.organisation_id)
        .bind(&id)
        .bind(actor.readable())
        .fetch_optional(&pool)
        .await?
        .ok_or_else(|| {
            ApiError::not_found(
                format!("There is no escalation policy {id}"),
                "Create it with PUT /v1/escalation-policies/{id}",
            )
        })?;
    let mut steps = steps.0;
    let mut connection = pool.acquire().await?;
    let hidden = schedules::hidden(&mut connection, &actor, &schedule_ids(&steps)).await?;
    steps.retain(|step| !step.target.is_one_of(&hidden));
    let policy = Policy {
        workspace: Some(workspace),
        name,
        services,
        default,
        steps,
    };
    Ok((etag(version), Json(policy)))
}

pub async fn put(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(id): Path<String>,
    headers: HeaderMap,
    Body(mut policy): Body<Policy>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("policies:write")?;
    actor.refuse_agent()?;
    check_key("policy", &id)?;
    policy.services.sort();
    policy.services.dedup();
    for service in &policy.services {
        check_key("service", service)?;
    }

    let mut transaction = pool.begin().await?;
    // One change at a time per organisation, so that two new defaults cannot collide.
    sqlx::query("SELECT 1 FROM organisations WHERE id = $1 FOR NO KEY UPDATE")
        .bind(&actor.organisation_id)
        .execute(&mut *transaction)
        .await?;
    let current: Option<(i32, String, String, Jsonb<Vec<Step>>)> = sqlx::query_as(
        "SELECT p.version, w.id, w.key, p.steps
         FROM escalation_policies p JOIN workspaces w ON w.id = p.workspace_id
         WHERE p.organisation_id = $1 AND p.id = $2",
    )
    .bind(&actor.organisation_id)
    .bind(&id)
    .fetch_optional(&mut *transaction)
    .await?;
    let mut kept = Vec::new();
    if let Some((_, at, _, steps)) = &current {
        // An id that something hidden has can only be said to be taken.
        if !actor.may_read(Some(at)) {
            return Err(ApiError::conflict(
                "id_taken",
                format!("The policy id {id} is taken"),
                "Choose another id",
            ));
        }
        actor.require_change(Some(at))?;
        // What they cannot see they did not get, so they cannot send it back. It stays.
        let ids = schedule_ids(&steps.0);
        let hidden = schedules::hidden(&mut transaction, &actor, &ids).await?;
        kept = steps.0.clone();
        kept.retain(|step| step.target.is_one_of(&hidden));
    }
    check_steps(&policy.steps, kept.len())?;
    check_targets(&mut transaction, &actor, &policy.steps).await?;
    check_version(&headers, current.as_ref().map(|(version, ..)| *version))?;
    let asked = policy.workspace.as_deref();
    let (workspace_id, workspace) = match current {
        None => {
            let new = workspaces::for_new(&mut transaction, &actor, asked).await?;
            (new.id, new.key)
        }
        Some((_, at, key, _)) => match asked {
            None => (at, key),
            Some(asked) => workspaces::move_to(&mut transaction, &actor, &at, asked)
                .await?
                .map_or((at, key), |moved| (moved.id, moved.key)),
        },
    };
    policy.workspace = Some(workspace);
    if policy.default {
        // Taking over changes the other policy, and what it is paged for.
        let other: Option<String> = sqlx::query_scalar(
            "SELECT workspace_id FROM escalation_policies
             WHERE organisation_id = $1 AND is_default AND id <> $2",
        )
        .bind(&actor.organisation_id)
        .bind(&id)
        .fetch_optional(&mut *transaction)
        .await?;
        if !actor.may_change(other.as_deref()) {
            return Err(ApiError::conflict(
                "default_taken",
                "A policy that you cannot change is the default",
                "Leave default out, or ask someone who can change that policy",
            ));
        }
        sqlx::query(
            "UPDATE escalation_policies SET is_default = false, version = version + 1
             WHERE organisation_id = $1 AND is_default AND id <> $2",
        )
        .bind(&actor.organisation_id)
        .bind(&id)
        .execute(&mut *transaction)
        .await?;
    }
    let version: i32 = sqlx::query_scalar(
        "INSERT INTO escalation_policies AS p
            (organisation_id, id, name, steps, is_default, workspace_id)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (organisation_id, id) DO UPDATE
         SET name = excluded.name, steps = excluded.steps, is_default = excluded.is_default,
             workspace_id = excluded.workspace_id, version = p.version + 1
         RETURNING version",
    )
    .bind(&actor.organisation_id)
    .bind(&id)
    .bind(&policy.name)
    .bind(Jsonb(&merged(&policy.steps, kept)))
    .bind(policy.default)
    .bind(&workspace_id)
    .fetch_one(&mut *transaction)
    .await?;
    save_services(&mut transaction, &actor, &id, &policy.services).await?;
    audit::record(&mut transaction, &actor, "policy.saved", &id, json!(policy)).await?;
    transaction.commit().await?;
    Ok((etag(version), Json(policy)))
}

/// In the order of their time.
fn merged(sent: &[Step], kept: Vec<Step>) -> Vec<Step> {
    let mut steps = kept;
    steps.extend_from_slice(sent);
    steps.sort_by_key(|step| step.after_minutes);
    steps
}

/// `kept` is how many steps stay that the sender does not see.
fn check_steps(steps: &[Step], kept: usize) -> Result<(), ApiError> {
    if steps.len() + kept == 0 || steps.len() > 20 {
        return Err(ApiError::invalid(
            "A policy needs 1 to 20 steps",
            "Send at least one step with a person or a schedule",
        ));
    }
    if !steps.is_sorted_by(|a, b| a.after_minutes < b.after_minutes) {
        return Err(ApiError::invalid(
            "The steps are not in order",
            "Give every step a higher after_minutes than the one before it",
        ));
    }
    if steps
        .iter()
        .any(|step| step.after_minutes > LONGEST_WAIT_MINUTES)
    {
        return Err(ApiError::invalid(
            "A step waits longer than a week",
            format!("Use at most {LONGEST_WAIT_MINUTES} for after_minutes"),
        ));
    }
    if steps.iter().any(|step| step.notify.is_empty()) {
        return Err(ApiError::invalid(
            "A step does not say how to notify",
            "Add push, sms or call to notify",
        ));
    }
    Ok(())
}

async fn check_targets(
    connection: &mut PgConnection,
    actor: &Actor,
    steps: &[Step],
) -> Result<(), ApiError> {
    let mut people = Vec::new();
    let mut schedules = Vec::new();
    for step in steps {
        match &step.target {
            Target::Person(key) => people.push(key.clone()),
            Target::Schedule(id) => schedules.push(id.clone()),
        }
    }
    check_people(connection, &actor.organisation_id, &people).await?;
    let known: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM schedules WHERE organisation_id = $1 AND id = ANY($2)
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(&schedules)
    .bind(actor.readable())
    .fetch_all(connection)
    .await?;
    match schedules.iter().find(|id| !known.contains(id)) {
        None => Ok(()),
        Some(id) => Err(ApiError::invalid(
            format!("There is no schedule {id}"),
            "Create it first with PUT /v1/schedules/{id}",
        )),
    }
}

async fn save_services(
    connection: &mut PgConnection,
    actor: &Actor,
    policy_id: &str,
    services: &[String],
) -> Result<(), ApiError> {
    let organisation_id = &actor.organisation_id;
    let taken: Option<(String, String, String)> = sqlx::query_as(
        "SELECT s.service, s.policy_id, p.workspace_id FROM service_policies s
         JOIN escalation_policies p
            ON p.organisation_id = s.organisation_id AND p.id = s.policy_id
         WHERE s.organisation_id = $1 AND s.service = ANY($2) AND s.policy_id <> $3 LIMIT 1",
    )
    .bind(organisation_id)
    .bind(services)
    .bind(policy_id)
    .fetch_optional(&mut *connection)
    .await?;
    if let Some((service, other, at)) = taken {
        if !actor.may_read(Some(&at)) {
            return Err(ApiError::conflict(
                "service_has_policy",
                format!("The service {service} already uses a policy"),
                "Ask someone who can see it to remove it there",
            ));
        }
        return Err(ApiError::conflict(
            "service_has_policy",
            format!("The service {service} already uses the policy {other}"),
            format!("Remove it from {other} first"),
        ));
    }
    sqlx::query("DELETE FROM service_policies WHERE organisation_id = $1 AND policy_id = $2")
        .bind(organisation_id)
        .bind(policy_id)
        .execute(&mut *connection)
        .await?;
    sqlx::query(
        "INSERT INTO service_policies (organisation_id, service, policy_id)
         SELECT $1, service, $3 FROM unnest($2::text[]) AS service",
    )
    .bind(organisation_id)
    .bind(services)
    .bind(policy_id)
    .execute(connection)
    .await?;
    Ok(())
}

/// The policy that handles a service.
#[derive(sqlx::FromRow)]
pub struct Handling {
    pub id: String,
    pub steps: Jsonb<Vec<Step>>,
    pub workspace_id: String,
    /// The key of that workspace.
    pub workspace: String,
}

/// The policy for a service, or else the default one.
pub async fn for_service(
    connection: &mut PgConnection,
    organisation_id: &str,
    service: &str,
) -> Result<Option<Handling>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id, p.steps, p.workspace_id, w.key AS workspace FROM escalation_policies p
         JOIN workspaces w ON w.id = p.workspace_id
         LEFT JOIN service_policies s
            ON s.organisation_id = p.organisation_id AND s.policy_id = p.id AND s.service = $2
         WHERE p.organisation_id = $1 AND (s.service IS NOT NULL OR p.is_default)
         ORDER BY s.service IS NULL LIMIT 1",
    )
    .bind(organisation_id)
    .bind(service)
    .fetch_optional(connection)
    .await
}
