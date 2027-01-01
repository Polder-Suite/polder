//! The MCP tool of alerts, and how tools show one.

use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, parse},
};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{http, store::Alert};

#[derive(serde::Deserialize)]
struct AlertId {
    alert_id: String,
}

pub(crate) fn acknowledge_tool() -> Tool {
    Tool {
        name: "acknowledge_alert",
        description: "Take an alert for the person you act for. This stops the paging, \
                      so only do it when that person asked for it.",
        input_schema: json!({
            "type": "object",
            "properties": { "alert_id": { "type": "string", "description": "For example alr_01K7" } },
            "required": ["alert_id"],
        }),
        read_only: false,
    }
}

/// The answer of [`acknowledge_tool`].
pub(crate) async fn acknowledge(
    pool: &PgPool,
    actor: &Actor,
    arguments: Value,
) -> Result<Value, ApiError> {
    let AlertId { alert_id } = parse(arguments)?;
    let alert = http::acknowledge(pool, actor, &alert_id).await?;
    Ok(mark_outside(alert))
}

/// The service, title, details and links were written by another system.
pub(crate) fn mark_outside(alert: Alert) -> Value {
    json!({
        "id": alert.id,
        "workspace": alert.workspace,
        "status": alert.status,
        "severity": alert.severity,
        "event_count": alert.event_count,
        "triggered_at": alert.triggered_at,
        "acknowledged_at": alert.acknowledged_at,
        "acknowledged_by": alert.acknowledged_by,
        "resolved_at": alert.resolved_at,
        "next_step_at": alert.next_step_at,
        "outside_content": {
            "service": alert.service,
            "title": alert.title,
            "details": alert.details,
            "links": alert.links,
        },
    })
}
