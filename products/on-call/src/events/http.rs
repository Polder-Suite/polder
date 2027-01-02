//! The route for events.

use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use chrono::Utc;
use polder_core::{
    access::ChangeableWorkspace,
    auth::{Actor, ActorKind},
    error::ApiError,
    http::Body,
    id, limits, workspaces,
};
use serde::Serialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use super::{
    domain::{Action, Event, Repaired},
    store::{self, Handled, Outcome},
};
use crate::{
    alerts::{self, EntryKind, NewAlert},
    limits::{EVENTS_A_DAY, EVENTS_A_MINUTE},
    policies,
};

#[derive(Serialize)]
struct Received {
    /// Nothing when a limit is reached. Then the event counts, but is not kept.
    event_id: Option<String>,
    alert_id: Option<String>,
    result: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<&'static str>,
}

pub(super) async fn receive(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(event): Body<Event>,
) -> Result<impl IntoResponse, ApiError> {
    actor.require("events:write")?;
    let event = Repaired::parse(event)?;

    let now = Utc::now();
    let event_id = id::new("evt");
    let mut transaction = pool.begin().await?;
    let mut warning = None;
    let workspace = workspace_of(&mut transaction, &actor, &event).await?;
    let open = match &event.dedup_key {
        None => None,
        Some(key) => {
            let service = &event.service;
            store::lock_key(&mut transaction, &actor, &workspace, service, key).await?;
            alerts::open_with_key(&mut transaction, &actor, &workspace, service, key).await?
        }
    };

    // Only what would make a new alert is refused, so an open one keeps its repeats and its end.
    let refusal = full(&mut transaction, &actor).await?;
    let is_kept = refusal.is_none();
    if let (Action::Trigger, None, Some(refusal)) = (event.action, &open, refusal) {
        let organisation = &actor.organisation_id;
        tracing::warn!(organisation, "Refused a new alert: {}", refusal.title);
        return Err(refusal);
    }

    let details = json!({ "event": event_id });
    let (outcome, alert) = match (event.action, open) {
        (Action::Trigger, Some(alert)) => {
            alerts::merge(&mut transaction, &alert, event.severity).await?;
            (Outcome::Merged, Some(alert))
        }
        (Action::Resolve, Some(alert)) => {
            alerts::resolve(&mut transaction, &alert, now).await?;
            let kind = EntryKind::Resolved;
            alerts::add_entry(&mut transaction, &alert, now, kind, None, details).await?;
            (Outcome::Resolved, Some(alert))
        }
        (Action::Resolve, None) => (Outcome::Ignored, None),
        (Action::Trigger, None) => {
            let policy = policies::route(
                &mut transaction,
                &actor.organisation_id,
                event.service.as_str(),
                workspace.id().unwrap_or_default(),
            )
            .await?;
            if policy.is_none() {
                let service = event.service.as_str();
                tracing::error!(service, "An alert has no escalation policy");
                warning = Some("Nobody is paged: there is no policy for this service or default");
            }
            let new = NewAlert {
                service: &event.service,
                dedup_key: event.dedup_key.as_ref(),
                severity: event.severity,
                title: &event.title,
                details: &event.details,
                links: &event.links,
                steps: policy.map_or_else(Vec::new, |policy| policy.steps.0),
            };
            let alert = alerts::insert(&mut transaction, &actor, &workspace, new, now).await?;
            let kind = EntryKind::Triggered;
            alerts::add_entry(&mut transaction, &alert, now, kind, None, details).await?;
            (Outcome::Created, Some(alert))
        }
    };
    let alert_id = alert.map(|alert| alert.id().to_owned());
    let handled = Handled {
        id: &event_id,
        event: &event,
        outcome,
        alert_id: alert_id.as_deref(),
        at: now,
    };
    if is_kept {
        store::insert(&mut transaction, &actor, &workspace, handled).await?;
    }
    transaction.commit().await?;
    let received = Received {
        event_id: is_kept.then_some(event_id),
        alert_id,
        result: outcome,
        warning,
    };
    Ok((StatusCode::ACCEPTED, Json(received)))
}

/// The answer when a limit on events is reached.
async fn full(
    connection: &mut PgConnection,
    actor: &Actor,
) -> Result<Option<ApiError>, sqlx::Error> {
    let of_token = limits::reached(connection, &EVENTS_A_MINUTE, &[&actor.token_id]).await?;
    if of_token.is_some() {
        return Ok(of_token);
    }
    limits::reached(connection, &EVENTS_A_DAY, &[&actor.organisation_id]).await
}

/// The workspace of an event. For a token of a service it is that of the token, also
/// when it is archived, so that no alert is lost. Others say which one, unless they can
/// change only one.
async fn workspace_of(
    connection: &mut PgConnection,
    actor: &Actor,
    event: &Repaired,
) -> Result<ChangeableWorkspace, ApiError> {
    let found = match event.workspace_key() {
        Some(key) => Some(workspaces::find(connection, actor, &key).await?),
        None => None,
    };
    let id = if actor.kind == ActorKind::Service {
        // Only its own can be found, so what was sent is that one.
        match actor.readable().and_then(<[String]>::first) {
            Some(own) => own.clone(),
            None => return Err(ApiError::internal("a service token without a workspace")),
        }
    } else {
        match found {
            Some(workspace) => workspace.id,
            None => workspaces::for_new(connection, actor, None).await?.id,
        }
    };
    actor.changeable_workspace(Some(&id))
}
