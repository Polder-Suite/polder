use axum::{Json, extract::State};
use chrono::{DateTime, Datelike, Utc};
use polder_core::{auth::Actor, error::ApiError, http::Query, workspaces};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use super::{policies, schedules};
use crate::{
    escalation::{Step, Target},
    rotation::on_call,
};

#[derive(Deserialize)]
pub struct Question {
    pub service: String,
    pub at: Option<DateTime<Utc>>,
    /// The key of a workspace. The answer is refused when another one handles the service.
    pub workspace: Option<String>,
}

#[derive(Serialize)]
pub struct Answer {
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

pub async fn get(
    State(pool): State<PgPool>,
    actor: Actor,
    Query(question): Query<Question>,
) -> Result<Json<Answer>, ApiError> {
    answer(&pool, &actor, question).await.map(Json)
}

pub async fn answer(pool: &PgPool, actor: &Actor, question: Question) -> Result<Answer, ApiError> {
    actor.require("schedules:read")?;
    let at = question.at.unwrap_or_else(Utc::now);
    schedules::check_year(at.year())?;
    let mut connection = pool.acquire().await?;
    let asked = question.workspace.as_deref();
    let filter = workspaces::filter(&mut connection, &actor.organisation_id, asked).await?;
    let handling =
        policies::for_service(&mut connection, &actor.organisation_id, &question.service)
            .await?
            .ok_or_else(|| {
                ApiError::conflict(
                    "no_policy",
                    format!("Nobody would be paged for {}", question.service),
                    "Add the service to a policy, or make one policy the default, \
                     with PUT /v1/escalation-policies/{id}",
                )
            })?;
    // Never an answer that reads as if nobody is paged.
    if filter.is_some_and(|workspace| workspace != handling.workspace_id) {
        return Err(ApiError::conflict(
            "other_workspace",
            format!(
                "{} is handled in the workspace {}",
                question.service, handling.workspace
            ),
            "Leave out workspace, or send that one",
        ));
    }
    let steps = handling.steps.0;
    let ids = schedule_ids(&steps);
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

pub fn schedule_ids(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .filter_map(|step| match &step.target {
            Target::Schedule(id) => Some(id.clone()),
            Target::Person(_) => None,
        })
        .collect()
}
