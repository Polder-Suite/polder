//! Who from Hub is who here. Everybody of the organisation gets in by signing in, so
//! nobody gives access. Only someone who was here before needs to be connected.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{Hub, HubPerson, outgoing::Failure, shown};
use crate::{
    accounts::{self, MANAGE, Permissions},
    audit,
    auth::Actor,
    error::ApiError,
    http::Body,
    sign_in::SignIn,
};

pub(super) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/hub", get(show))
        .route("/hub/people", get(list))
        .route("/hub/people/{subject}", put(connect))
}

#[derive(sqlx::FromRow)]
pub(super) struct Known {
    pub person_id: String,
    pub organisation_id: String,
    pub key: String,
    pub has_account: bool,
    pub permissions: Permissions,
    pub is_blocked: bool,
}

/// Looks only at who someone is there. A key, name or email that is the same proves
/// nothing.
pub(super) async fn find_known(
    connection: &mut PgConnection,
    subject: &str,
) -> Result<Option<Known>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id AS person_id, p.organisation_id, p.key,
            a.person_id IS NOT NULL AS has_account,
            a.permissions, l.blocked_at IS NOT NULL AS is_blocked
         FROM linked_people l
         JOIN people p ON p.id = l.person_id
         LEFT JOIN local_accounts a ON a.person_id = p.id
         WHERE l.subject = $1",
    )
    .bind(subject)
    .fetch_optional(connection)
    .await
}

/// The caller knows that this is the same human, and that neither is linked.
pub(super) async fn save_link(
    connection: &mut PgConnection,
    person_id: &str,
    subject: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO linked_people (subject, person_id) VALUES ($1, $2)")
        .bind(subject)
        .bind(person_id)
        .execute(connection)
        .await?;
    Ok(())
}

/// For a person who manages accounts, or their own token.
fn check_reader(actor: &Actor) -> Result<(), ApiError> {
    actor.refuse_agent()?;
    actor.person()?;
    actor.require(MANAGE)
}

/// For the settings page.
async fn show(
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    check_reader(&actor)?;
    Ok(Json(json!({ "hub": shown(&sign_in)? })))
}

/// Asks Hub, so this is not on the way of anything that must work without it. Only the
/// people of the Hub organisation that belongs to the organisation here.
async fn people_in_hub(
    pool: &PgPool,
    sign_in: &SignIn,
    organisation_id: &str,
) -> Result<Vec<HubPerson>, ApiError> {
    let theirs: Option<String> = sqlx::query_scalar(
        "SELECT hub_organisation_id FROM hub_organisations WHERE organisation_id = $1",
    )
    .bind(organisation_id)
    .fetch_optional(pool)
    .await?;
    let hub = Hub::of(sign_in)?;
    let caller = hub.caller().map_err(Failure::into_error)?;
    let mut people = super::people(caller, hub.secret)
        .await
        .map_err(Failure::into_error)?
        .people;
    people.retain(|person| !person.deleted && Some(&person.organisation_id) == theirs.as_ref());
    Ok(people)
}

#[derive(Serialize)]
struct Listed {
    #[serde(flatten)]
    person: HubPerson,
    /// The key of this person here, when they are connected.
    person_key: Option<String>,
    /// Someone here has the same key, and nobody knows whether that is the same human.
    same_key: bool,
}

/// The people in Hub, and who they are here.
async fn list(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    check_reader(&actor)?;
    let people = people_in_hub(&pool, &sign_in, &actor.organisation_id).await?;
    let here: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT p.key, l.subject
         FROM people p
         LEFT JOIN linked_people l ON l.person_id = p.id
         WHERE p.organisation_id = $1",
    )
    .bind(&actor.organisation_id)
    .fetch_all(&pool)
    .await?;
    let mut by_subject = HashMap::new();
    let mut not_linked = HashSet::new();
    for (key, subject) in here {
        match subject {
            Some(subject) => {
                by_subject.insert(subject, key);
            }
            None => {
                not_linked.insert(key);
            }
        }
    }
    let items: Vec<Listed> = people
        .into_iter()
        .map(|person| {
            let person_key = by_subject.remove(&person.subject);
            Listed {
                same_key: person_key.is_none() && not_linked.contains(&person.key),
                person_key,
                person,
            }
        })
        .collect();
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connect {
    /// The key of the person here that this is.
    same_as: String,
}

/// Says that someone in Hub is a person who was here already, such as one who is on a
/// schedule. Only before their first sign-in here.
async fn connect(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(subject): Path<String>,
    Body(new): Body<Connect>,
) -> Result<Json<Value>, ApiError> {
    actor.require_session("Only a person who is signed in can connect people")?;
    actor.require(MANAGE)?;
    // Who this is comes from Hub, and not from whoever asks.
    let people = people_in_hub(&pool, &sign_in, &actor.organisation_id).await?;
    let person = people.into_iter().find(|person| person.subject == subject);
    let person = person.ok_or_else(|| {
        ApiError::not_found(
            "This person is not in Polder Hub",
            "Look up the subject with GET /v1/hub/people",
        )
    })?;

    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    manager.require_manage()?;
    if find_known(&mut transaction, &subject).await?.is_some() {
        return Err(ApiError::conflict(
            "already_linked",
            format!("{} is connected to a person here already", person.name),
            "Look up who that is with GET /v1/hub/people",
        ));
    }
    let key = new.same_as;
    let found = accounts::find_target(&mut transaction, &actor, &manager, &key).await?;
    check_not_linked(&mut transaction, &found.person_id).await?;
    save_link(&mut transaction, &found.person_id, &subject).await?;
    let details = json!({ "as": person.key });
    audit::record(&mut transaction, &actor, "person.connected", &key, details).await?;
    transaction.commit().await?;
    Ok(Json(json!({ "key": key })))
}

/// One person here is one person there.
async fn check_not_linked(connection: &mut PgConnection, person_id: &str) -> Result<(), ApiError> {
    let is_linked: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM linked_people WHERE person_id = $1)")
            .bind(person_id)
            .fetch_one(connection)
            .await?;
    if is_linked {
        return Err(ApiError::conflict(
            "already_linked",
            "That person here is somebody else in Polder Hub already",
            "Choose another person",
        ));
    }
    Ok(())
}
