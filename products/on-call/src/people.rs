//! The people that schedules, policies and incidents name.

use axum::http::StatusCode;
use polder_core::{access, auth::Actor, error::ApiError, people::check_people};
use serde::Serialize;
use sqlx::PgConnection;

/// The key of someone in the organisation of the actor. Only looking them up makes one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub(crate) struct Person(String);

impl Person {
    pub async fn find(
        connection: &mut PgConnection,
        actor: &Actor,
        key: &str,
    ) -> Result<Self, ApiError> {
        let key = key.to_owned();
        check_people(
            connection,
            &actor.organisation_id,
            std::slice::from_ref(&key),
        )
        .await?;
        Ok(Self(key))
    }

    /// Whoever asks, or the person an agent acts for.
    pub fn acting(actor: &Actor) -> Result<Self, ApiError> {
        Ok(Self(actor.person()?.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Which of these people cannot be given work in the workspace.
pub(crate) async fn not_members(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace_id: &str,
    people: &[String],
) -> Result<Vec<String>, sqlx::Error> {
    let Some(members) = access::members_of(connection, organisation_id, workspace_id).await? else {
        return Ok(Vec::new());
    };
    let mut found: Vec<String> = people
        .iter()
        .filter(|person| !members.contains(person))
        .cloned()
        .collect();
    found.sort();
    found.dedup();
    Ok(found)
}

/// Refuses to put someone in a workspace's rota or policy who is not a member of it.
/// `there` are those who are in it already.
pub(crate) async fn check_members(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace_id: &str,
    people: &[String],
    there: &[String],
) -> Result<(), ApiError> {
    let mut outside = not_members(connection, organisation_id, workspace_id, people).await?;
    outside.retain(|person| !there.contains(person));
    if outside.is_empty() {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::BAD_REQUEST,
        "not_in_workspace",
        format!("Not a member of this workspace: {}", outside.join(", ")),
        "Add them to the workspace in Polder Hub, or choose someone who is a member",
    ))
}

/// The keys of those who deleted their account.
pub(crate) async fn deleted(
    connection: &mut PgConnection,
    organisation_id: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT key FROM people WHERE organisation_id = $1 AND deleted_at IS NOT NULL",
    )
    .bind(organisation_id)
    .fetch_all(connection)
    .await
}

/// The key and name of everybody, to show names in a text.
pub(crate) async fn names(
    connection: &mut PgConnection,
    actor: &Actor,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    sqlx::query_as("SELECT key, name FROM people WHERE organisation_id = $1")
        .bind(&actor.organisation_id)
        .fetch_all(connection)
        .await
}
