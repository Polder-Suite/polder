//! Who would be paged for a service at a moment. It joins policies with schedules, and
//! has no tables of its own.

use axum::{Json, Router, extract::State, routing};
use chrono::{DateTime, Datelike, Utc};
use polder_core::{
    auth::{Actor, ActorKind},
    error::ApiError,
    http::Query,
    mcp::{Tool, parse},
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    policies::{self, Target},
    schedules::{self, on_call},
};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/on-call", routing::get(get))
}

#[derive(Deserialize)]
struct Question {
    service: String,
    at: Option<DateTime<Utc>>,
    /// The key of a workspace. Left out is where an alert for the service would go.
    workspace: Option<String>,
}

#[derive(Serialize)]
struct Answer {
    service: String,
    at: DateTime<Utc>,
    policy: String,
    /// The key of the workspace of that policy.
    workspace: String,
    steps: Vec<AnswerStep>,
}

#[derive(Serialize)]
struct AnswerStep {
    after_minutes: u32,
    /// Empty when the schedule has nobody at that moment.
    person: Option<String>,
    until: Option<DateTime<Utc>>,
}

async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(question): Query<Question>,
) -> Result<Json<Answer>, ApiError> {
    answer(&pool, &actor, question).await.map(Json)
}

async fn answer(pool: &PgPool, actor: &Actor, question: Question) -> Result<Answer, ApiError> {
    actor.require("schedules:read")?;
    let at = question.at.unwrap_or_else(Utc::now);
    schedules::check_year(at.year())?;
    let mut connection = pool.acquire().await?;
    let workspace_id = match question.workspace.as_deref() {
        Some(key) => workspaces::find(&mut connection, actor, key).await?.id,
        // A token of a service has one, also when it is archived.
        None => match actor.readable() {
            Some([own]) if actor.kind == ActorKind::Service => own.clone(),
            _ => workspaces::for_new(&mut connection, actor, None).await?.id,
        },
    };
    let handling = policies::route(
        &mut connection,
        &actor.organisation_id,
        &question.service,
        &workspace_id,
    )
    .await?
    .ok_or_else(|| {
        ApiError::conflict(
            "no_policy",
            format!("Nobody would be paged for {}", question.service),
            "Add the service to a policy, or make one policy the default, \
             with PUT /v1/escalation-policies/{id}",
        )
    })?;
    let steps = handling.steps.0;
    let ids = policies::schedules_in(&steps);
    let schedules = schedules::load(&mut connection, &actor.organisation_id, &ids, at).await?;
    let steps = steps
        .into_iter()
        .map(|step| {
            let (person, until) = match &step.target {
                Target::Person(key) => (Some(key.clone()), None),
                Target::Schedule(id) => schedules
                    .get(id)
                    .and_then(|(rotation, overrides)| on_call(rotation, overrides, at))
                    .map_or((None, None), |shift| (Some(shift.person), shift.until)),
            };
            AnswerStep {
                after_minutes: step.after_minutes,
                person,
                until,
            }
        })
        .collect();
    Ok(Answer {
        service: question.service,
        at,
        policy: handling.id,
        workspace: handling.workspace,
        steps,
    })
}

/// The MCP tool.
pub(crate) fn tool() -> Tool {
    Tool {
        name: "who_is_on_call",
        description: "Who is on duty for a service, now or at another moment? \
                      Shows every escalation step.",
        input_schema: json!({
            "type": "object",
            "properties": {
                "service": { "type": "string", "description": "For example checkout-api" },
                "workspace": {
                    "type": "string",
                    "description": "The key of a workspace. Left out is the only one you can change.",
                },
                "at": {
                    "type": "string",
                    "format": "date-time",
                    "description": "RFC 3339. Leave it out for now.",
                },
            },
            "required": ["service"],
        }),
        read_only: true,
    }
}

/// The answer of [`tool`].
pub(crate) async fn tool_answer(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let question: Question = parse(arguments)?;
    Ok(json!(answer(pool, actor, question).await?))
}
