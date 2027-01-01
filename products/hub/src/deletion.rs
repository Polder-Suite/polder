//! Deleting your own account.
//!
//! One GitHub account is a person in every organisation that it is in, and all of those
//! go. An organisation with nobody else who has an account goes as a whole. In the others
//! the person stays as "Deleted person", and the work of the team stays.
//!
//! The products hear about it when they next ask Hub, see `polder_core::hub`.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use polder_core::{
    accounts::{self, Permissions},
    auth::Actor,
    erasure,
    error::ApiError,
    http::Body,
    sign_in::SignIn,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{erasure::ERASURE, organisations, roles};

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/account/deletion", get(preview))
        // A `POST`, because it says what it agrees to in its body.
        .route("/account/delete", post(delete))
}

/// What deleting the account does to one organisation.
#[derive(Serialize)]
struct Outcome {
    name: String,
    /// Nobody else has an account there, so it goes with everything in it.
    deleted: bool,
    /// Others stay and this person is their only admin, so one of them must be made an
    /// admin first.
    needs_admin: bool,
    #[serde(skip)]
    organisation_id: String,
    #[serde(skip)]
    person_id: String,
}

#[derive(sqlx::FromRow)]
struct Person {
    id: String,
    organisation_id: String,
    organisation: String,
    permissions: Permissions,
}

/// The person of this session and those of the same GitHub account, in the order in
/// which their organisations are locked.
async fn mine(connection: &mut PgConnection, actor: &Actor) -> Result<Vec<Person>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.organisation_id, o.name AS organisation, a.permissions
         FROM people p
         JOIN organisations o ON o.id = p.organisation_id
         JOIN local_accounts a ON a.person_id = p.id
         WHERE (p.organisation_id = $1 AND p.key = $2)
            OR p.id IN (SELECT other.person_id FROM people me
                JOIN github_accounts mine ON mine.person_id = me.id
                JOIN github_accounts other ON other.github_id = mine.github_id
                WHERE me.organisation_id = $1 AND me.key = $2)
         ORDER BY p.organisation_id",
    )
    .bind(&actor.organisation_id)
    .bind(actor.person()?)
    .fetch_all(connection)
    .await?)
}

/// Locks the organisations of these people, so that the answer still holds when it is
/// acted on.
async fn outcomes(
    connection: &mut PgConnection,
    people: &[Person],
) -> Result<Vec<Outcome>, ApiError> {
    let mut found = Vec::new();
    for person in people {
        accounts::lock(connection, &person.organisation_id).await?;
        let others: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM local_accounts a
             JOIN people p ON p.id = a.person_id
             WHERE p.organisation_id = $1 AND p.id <> $2)",
        )
        .bind(&person.organisation_id)
        .bind(&person.id)
        .fetch_one(&mut *connection)
        .await?;
        let needs_admin = others
            && match roles::check_admin_stays(
                connection,
                &person.organisation_id,
                &person.id,
                &person.permissions,
            )
            .await
            {
                Ok(()) => false,
                Err(error) if error.code == "last_account" => true,
                Err(error) => return Err(error),
            };
        found.push(Outcome {
            name: person.organisation.clone(),
            deleted: !others,
            needs_admin,
            organisation_id: person.organisation_id.clone(),
            person_id: person.id.clone(),
        });
    }
    Ok(found)
}

fn require_person(actor: &Actor) -> Result<(), ApiError> {
    actor.require_session("Only a person who is signed in can delete their account")
}

/// What deleting would do, to show before it happens.
async fn preview(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    require_person(&actor)?;
    let mut transaction = pool.begin().await?;
    let people = mine(&mut transaction, &actor).await?;
    let mut organisations = outcomes(&mut transaction, &people).await?;
    organisations.sort_by(|one, two| one.name.cmp(&two.name));
    Ok(Json(json!({ "organisations": organisations })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    /// The names of the organisations that go as a whole, as the preview said them.
    delete_organisations: Vec<String>,
}

async fn delete(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(asked): Body<Delete>,
) -> Result<Response, ApiError> {
    require_person(&actor)?;
    let mut transaction = pool.begin().await?;
    // So that no sign-in or invitation adds an organisation in the meantime.
    organisations::lock_accounts(&mut transaction).await?;
    let people = mine(&mut transaction, &actor).await?;
    let found = outcomes(&mut transaction, &people).await?;

    let stuck: Vec<&str> = found
        .iter()
        .filter(|outcome| outcome.needs_admin)
        .map(|outcome| outcome.name.as_str())
        .collect();
    if !stuck.is_empty() {
        return Err(ApiError::conflict(
            "last_account",
            format!("You are the only admin of {}", stuck.join(", ")),
            "Make someone else an admin there first",
        ));
    }
    let mut going: Vec<&str> = found
        .iter()
        .filter(|outcome| outcome.deleted)
        .map(|outcome| outcome.name.as_str())
        .collect();
    going.sort_unstable();
    let mut agreed: Vec<&str> = asked
        .delete_organisations
        .iter()
        .map(String::as_str)
        .collect();
    agreed.sort_unstable();
    if going != agreed {
        return Err(ApiError::conflict(
            "deletion_changed",
            "What deleting your account does is not what you agreed to",
            "Read GET /v1/account/deletion again, and send the names of the organisations \
             that it says are deleted",
        ));
    }

    for outcome in &found {
        if outcome.deleted {
            sqlx::query("INSERT INTO deleted_organisations (id) VALUES ($1)")
                .bind(&outcome.organisation_id)
                .execute(&mut *transaction)
                .await?;
            erasure::organisation(&mut transaction, &ERASURE, &outcome.organisation_id).await?;
        } else {
            erasure::person(
                &mut transaction,
                &ERASURE,
                &outcome.organisation_id,
                &outcome.person_id,
            )
            .await?;
        }
    }
    transaction.commit().await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    sign_in.clear_session_cookie(&mut response)?;
    Ok(response)
}
