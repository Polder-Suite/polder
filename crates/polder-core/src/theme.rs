//! The theme a person chose for the screens. It is part of their profile in Hub, so it is
//! the same in every product. A product keeps a copy and passes a change on to Hub.

use std::sync::Arc;

use axum::{Extension, Router, extract::State, http::StatusCode, routing::put};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use crate::{audit, auth::Actor, error::ApiError, http::Body, hub, sign_in::SignIn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum Theme {
    System,
    Light,
    Dark,
}

/// The body of a change, here and from a product to Hub.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub theme: Theme,
}

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/session/theme", put(set))
}

/// Keeps the choice of the person with this subject.
pub async fn save(
    connection: &mut PgConnection,
    subject: &str,
    theme: Theme,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO themes (subject, theme) VALUES ($1, $2)
         ON CONFLICT (subject) DO UPDATE SET theme = excluded.theme",
    )
    .bind(subject)
    .bind(theme)
    .execute(connection)
    .await?;
    Ok(())
}

/// Nothing when this person never chose one.
pub(crate) async fn find(pool: &PgPool, actor: &Actor) -> Result<Option<Theme>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT t.theme FROM people p
         LEFT JOIN linked_people l ON l.person_id = p.id
         JOIN themes t ON t.subject = coalesce(l.subject, p.id)
         WHERE p.organisation_id = $1 AND p.key = $2",
    )
    .bind(&actor.organisation_id)
    .bind(&actor.person_key)
    .fetch_optional(pool)
    .await
}

async fn set(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(new): Body<Choice>,
) -> Result<StatusCode, ApiError> {
    actor.require_session("Only a person who is signed in can choose a theme")?;
    let key = actor.person()?;
    let (person_id, subject): (String, Option<String>) = sqlx::query_as(
        "SELECT p.id, l.subject FROM people p
         LEFT JOIN linked_people l ON l.person_id = p.id
         WHERE p.organisation_id = $1 AND p.key = $2",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .fetch_one(&pool)
    .await?;
    // Hub first, or its next copy would put the old one back. Someone who came in with
    // the command `sign-in` may not be known in Hub.
    if let Some(subject) = &subject {
        hub::save_theme(&sign_in, subject, new.theme).await?;
    }
    let mut transaction = pool.begin().await?;
    save(
        &mut transaction,
        subject.as_deref().unwrap_or(&person_id),
        new.theme,
    )
    .await?;
    let details = json!({ "theme": new.theme });
    audit::record(&mut transaction, &actor, "theme.changed", key, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
