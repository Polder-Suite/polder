//! Receiving events. Losing an alert is the one failure this must not have, so
//! it repairs small mistakes in an event instead of refusing it.

use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use chrono::Utc;
use polder_core::{auth::Actor, error::ApiError, http::Body, id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, types::Json as Jsonb};

use super::{alerts, policies};

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Action {
    Trigger,
    Resolve,
}

/// Unknown fields are ignored, so a tool that sends more still works.
#[derive(Deserialize, Serialize)]
pub struct Event {
    action: Action,
    service: String,
    dedup_key: Option<String>,
    /// From 1, the most serious, to 4.
    #[serde(default = "default_severity")]
    severity: i64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    details: Value,
    #[serde(default)]
    links: Vec<String>,
}

fn default_severity() -> i64 {
    3
}

#[derive(Serialize)]
pub struct Received {
    event_id: String,
    alert_id: Option<String>,
    result: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<&'static str>,
}

pub async fn receive(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(event): Body<Event>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("events:write")?;
    let event = repair(event);
    if event.service.is_empty() {
        return Err(ApiError::invalid(
            "The service is empty",
            "Send the key of the service, for example checkout-api",
        ));
    }
    if event.action == Action::Resolve && event.dedup_key.is_none() {
        return Err(ApiError::invalid(
            "A resolve event needs a dedup_key",
            "Send the dedup_key of the event that opened the alert",
        ));
    }

    let now = Utc::now();
    let event_id = id::new("evt");
    let mut transaction = pool.begin().await?;
    let mut warning = None;
    // Two events with the same key wait for each other here.
    let open = match &event.dedup_key {
        None => None,
        Some(key) => {
            let lock = json!([actor.organisation_id, event.service, key]).to_string();
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
                .bind(lock)
                .execute(&mut *transaction)
                .await?;
            sqlx::query_scalar::<_, String>(
                "SELECT id FROM alerts
                 WHERE organisation_id = $1 AND service = $2 AND dedup_key = $3
                   AND status <> 'resolved'
                 FOR UPDATE",
            )
            .bind(&actor.organisation_id)
            .bind(&event.service)
            .bind(key)
            .fetch_optional(&mut *transaction)
            .await?
        }
    };

    let (result, alert_id) = match (event.action, open) {
        (Action::Trigger, Some(alert_id)) => {
            sqlx::query(
                "UPDATE alerts SET event_count = event_count + 1, severity = least(severity, $2)
                 WHERE id = $1",
            )
            .bind(&alert_id)
            .bind(event.severity as i16)
            .execute(&mut *transaction)
            .await?;
            ("merged", Some(alert_id))
        }
        (Action::Resolve, Some(alert_id)) => {
            sqlx::query(
                "UPDATE alerts SET status = 'resolved', resolved_at = $2, next_step_at = NULL
                 WHERE id = $1",
            )
            .bind(&alert_id)
            .bind(now)
            .execute(&mut *transaction)
            .await?;
            let details = json!({ "event": event_id });
            alerts::add_entry(&mut transaction, &alert_id, now, "resolved", None, details).await?;
            ("resolved", Some(alert_id))
        }
        (Action::Resolve, None) => ("ignored", None),
        (Action::Trigger, None) => {
            let policy =
                policies::for_service(&mut transaction, &actor.organisation_id, &event.service)
                    .await?;
            if policy.is_none() {
                tracing::error!(service = event.service, "An alert has no escalation policy");
                warning = Some("Nobody is paged: there is no policy for this service or default");
            }
            // The workspace of the policy, also when it is archived: an alert is never lost.
            let (workspace, steps) = match policy {
                Some(policy) => (Some(policy.workspace_id), policy.steps.0),
                None => (None, Vec::new()),
            };
            let alert_id = id::new("alr");
            sqlx::query(
                "INSERT INTO alerts
                    (id, organisation_id, service, dedup_key, status, severity, title, details,
                     links, triggered_at, steps, steps_start_at, next_step_at, workspace_id)
                 VALUES ($1, $2, $3, $4, 'triggered', $5, $6, $7, $8, $9, $10, $9, $11, $12)",
            )
            .bind(&alert_id)
            .bind(&actor.organisation_id)
            .bind(&event.service)
            .bind(event.dedup_key.as_ref().unwrap_or(&alert_id))
            .bind(event.severity as i16)
            .bind(&event.title)
            .bind(&event.details)
            .bind(&event.links)
            .bind(now)
            .bind(Jsonb(&steps))
            // The worker decides when the first step is due.
            .bind((!steps.is_empty()).then_some(now))
            .bind(&workspace)
            .execute(&mut *transaction)
            .await?;
            let details = json!({ "event": event_id });
            alerts::add_entry(&mut transaction, &alert_id, now, "triggered", None, details).await?;
            ("created", Some(alert_id))
        }
    };
    sqlx::query(
        "INSERT INTO events (id, organisation_id, token_id, received_at, event, result, alert_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&event_id)
    .bind(&actor.organisation_id)
    .bind(&actor.token_id)
    .bind(now)
    .bind(Jsonb(&event))
    .bind(result)
    .bind(&alert_id)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    let received = Received {
        event_id,
        alert_id,
        result,
        warning,
    };
    Ok((StatusCode::ACCEPTED, Json(received)))
}

fn repair(mut event: Event) -> Event {
    event.service = clean(&event.service, 200);
    event.dedup_key = event
        .dedup_key
        .map(|key| clean(&key, 500))
        .filter(|key| !key.is_empty());
    event.title = clean(&event.title, 500);
    if event.title.is_empty() {
        event.title = format!("Alert for {}", event.service);
    }
    event.severity = event.severity.clamp(1, 4);
    event.links = event.links.iter().map(|link| clean(link, 2000)).collect();
    if event.details.is_null() {
        event.details = json!({});
    }
    remove_null_characters(&mut event.details);
    event
}

/// Postgres cannot store the null character.
fn clean(text: &str, max: usize) -> String {
    let text = text.replace('\0', "");
    text.trim().chars().take(max).collect()
}

fn remove_null_characters(value: &mut Value) {
    match value {
        Value::String(text) => text.retain(|c| c != '\0'),
        Value::Array(items) => items.iter_mut().for_each(remove_null_characters),
        Value::Object(fields) => {
            *fields = std::mem::take(fields)
                .into_iter()
                .map(|(key, mut value)| {
                    remove_null_characters(&mut value);
                    (key.replace('\0', ""), value)
                })
                .collect();
        }
        _ => {}
    }
}
