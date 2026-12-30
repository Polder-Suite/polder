//! The HTTP API.

pub mod alerts;
pub mod events;
pub mod on_call;
pub mod people;
pub mod policies;
pub mod schedules;

use polder_core::error::ApiError;
use sqlx::PgConnection;

/// Every name must be a person in this workspace.
async fn check_people(
    connection: &mut PgConnection,
    workspace_id: &str,
    keys: &[String],
) -> Result<(), ApiError> {
    let missing: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT key FROM unnest($2::text[]) AS key
         WHERE NOT EXISTS
            (SELECT 1 FROM people WHERE people.workspace_id = $1 AND people.key = key.key)
         ORDER BY key",
    )
    .bind(workspace_id)
    .bind(keys)
    .fetch_all(connection)
    .await?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(ApiError::invalid(
        format!("Unknown people: {}", missing.join(", ")),
        "Add them first with PUT /v1/people/{key}",
    ))
}
