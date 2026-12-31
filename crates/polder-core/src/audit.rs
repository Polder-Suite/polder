//! The audit log: who changed what, and for whom.

use serde_json::Value;
use sqlx::PgConnection;

use crate::auth::Actor;

/// For what nobody who is signed in did: the command line, or the server by itself.
pub(crate) async fn record_server(
    connection: &mut PgConnection,
    organisation_id: &str,
    action: &str,
    target: &str,
    details: Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO audit_log (organisation_id, actor_kind, action, target, details)
         VALUES ($1, 'server', $2, $3, $4)",
    )
    .bind(organisation_id)
    .bind(action)
    .bind(target)
    .bind(details)
    .execute(connection)
    .await?;
    Ok(())
}

/// Call this in the same transaction as the change.
pub async fn record(
    connection: &mut PgConnection,
    actor: &Actor,
    action: &str,
    target: &str,
    details: Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO audit_log
            (organisation_id, token_id, actor_kind, person_key, action, target, details)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&actor.organisation_id)
    .bind(&actor.token_id)
    .bind(actor.kind.as_str())
    .bind(&actor.person_key)
    .bind(action)
    .bind(target)
    .bind(details)
    .execute(connection)
    .await?;
    Ok(())
}
