//! Who from Hub gets in here, and with which permissions.

use std::{collections::HashMap, sync::Arc};

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{Hub, HubPerson, address, outgoing::Failure, shown};
use crate::{
    accounts::{self, MANAGE, Manager, Permissions},
    audit,
    auth::Actor,
    error::ApiError,
    http::Body,
    people,
    sign_in::SignIn,
};

pub(super) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/hub", get(show))
        .route("/hub/everyone", put(set_everyone))
        .route("/hub/people", get(list))
        .route("/hub/people/{subject}", put(give_access))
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
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    check_reader(&actor)?;
    let everyone: Option<Option<Vec<String>>> = sqlx::query_scalar(
        "SELECT everyone_permissions FROM hub_organisations WHERE organisation_id = $1",
    )
    .bind(&actor.organisation_id)
    .fetch_optional(&pool)
    .await?;
    Ok(Json(json!({
        "hub": shown(&sign_in)?,
        "everyone_permissions": everyone.flatten(),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Everyone {
    /// `null` lets in only people who were given access.
    permissions: Option<Vec<String>>,
}

async fn set_everyone(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(new): Body<Everyone>,
) -> Result<StatusCode, ApiError> {
    actor.require_session("Only a person who is signed in can change who gets in")?;
    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    manager.require_manage()?;
    if let Some(names) = &new.permissions {
        // Always names, because "all" would make everybody an administrator.
        accounts::check_names(names, sign_in.product)?;
        manager.require_covers(&new.permissions)?;
    }
    let changed = sqlx::query(
        "UPDATE hub_organisations SET everyone_permissions = $2 WHERE organisation_id = $1",
    )
    .bind(&actor.organisation_id)
    .bind(&new.permissions)
    .execute(&mut *transaction)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found(
            "This organisation is not one of Polder Hub",
            "Sign in with Polder Hub and try again",
        ));
    }
    let details = json!({ "permissions": new.permissions });
    let hub = address(&sign_in)?;
    audit::record(&mut transaction, &actor, "hub.everyone", hub, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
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
        .map_err(Failure::into_error)?;
    people.retain(|person| Some(&person.organisation_id) == theirs.as_ref());
    Ok(people)
}

#[derive(Serialize)]
struct Listed {
    #[serde(flatten)]
    person: HubPerson,
    /// The key of this person here, when they are connected.
    person_key: Option<String>,
    has_access: bool,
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
    let here: Vec<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT p.key, l.subject, a.person_id IS NOT NULL
         FROM people p
         LEFT JOIN linked_people l ON l.person_id = p.id
         LEFT JOIN local_accounts a ON a.person_id = p.id
         WHERE p.organisation_id = $1",
    )
    .bind(&actor.organisation_id)
    .fetch_all(&pool)
    .await?;
    let mut by_subject = HashMap::new();
    let mut not_linked = HashMap::new();
    for (key, subject, has_account) in here {
        match subject {
            Some(subject) => by_subject.insert(subject, (key, has_account)),
            None => not_linked.insert(key, ("".to_owned(), has_account)),
        };
    }
    let items: Vec<Listed> = people
        .into_iter()
        .map(|person| {
            let known = by_subject.remove(&person.subject);
            Listed {
                has_access: known.as_ref().is_some_and(|(_, has_account)| *has_account),
                same_key: known.is_none() && not_linked.contains_key(&person.key),
                person_key: known.map(|(key, _)| key),
                person,
            }
        })
        .collect();
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewAccess {
    /// `["all"]`, or the names.
    permissions: Vec<String>,
    /// The key of the person here that this is. For someone who is not connected yet.
    same_as: Option<String>,
    /// This is somebody else than the person here with the same key.
    #[serde(default)]
    someone_new: bool,
}

/// Gives someone from Hub access, or changes what they may do.
async fn give_access(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(subject): Path<String>,
    Body(new): Body<NewAccess>,
) -> Result<Json<Value>, ApiError> {
    actor.require_session("Only a person who is signed in can give access")?;
    actor.require(MANAGE)?;
    let permissions = accounts::from_names(new.permissions, sign_in.product)?;
    // Who this is comes from Hub, and not from whoever asks.
    let people = people_in_hub(&pool, &sign_in, &actor.organisation_id).await?;
    let person = people.into_iter().find(|person| person.subject == subject);
    let person = person.ok_or_else(|| {
        ApiError::not_found(
            "This person is not in Polder Hub",
            "Look up the subject with GET /v1/hub/people",
        )
    })?;
    let (name, login) = (person.name, person.key);

    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    manager.require_manage()?;
    manager.require_covers(&permissions)?;
    let connection = &mut transaction;
    let known = find_known(connection, &subject).await?;
    let key = match (known, new.same_as) {
        (Some(known), None) => known.key,
        (Some(_), Some(_)) => {
            return Err(ApiError::conflict(
                "already_linked",
                format!("{name} is connected to a person here already"),
                "Leave out same_as to change what they may do",
            ));
        }
        (None, Some(key)) => {
            let found = accounts::find_target(connection, &actor, &manager, &key).await?;
            check_not_linked(connection, &found.person_id).await?;
            save_link(connection, &found.person_id, &subject).await?;
            key
        }
        (None, None) => {
            let is_taken: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM people WHERE organisation_id = $1 AND key = $2)",
            )
            .bind(&actor.organisation_id)
            .bind(&login)
            .fetch_one(&mut **connection)
            .await?;
            if is_taken && !new.someone_new {
                return Err(ApiError::conflict(
                    "same_key",
                    format!("There is a person {login:?} here already"),
                    "Send same_as with that key when this is the same person, or \
                     \"someone_new\": true when it is somebody else",
                ));
            }
            let organisation = &actor.organisation_id;
            let (person_id, key) =
                people::add_with_free_key(connection, organisation, &login, &name).await?;
            save_link(connection, &person_id, &subject).await?;
            key
        }
    };
    save_permissions(connection, &actor, &manager, &key, &permissions).await?;
    let details = json!({ "permissions": accounts::to_names(&permissions), "as": login });
    audit::record(connection, &actor, "access.given", &key, details).await?;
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
            "Choose another person, or send \"someone_new\": true",
        ));
    }
    Ok(())
}

async fn save_permissions(
    connection: &mut PgConnection,
    actor: &Actor,
    manager: &Manager,
    key: &str,
    permissions: &Permissions,
) -> Result<(), ApiError> {
    let target = accounts::find_target(connection, actor, manager, key).await?;
    let loses = target.has_account && !accounts::covers(permissions, &target.permissions);
    if loses {
        accounts::check_someone_stays(
            connection,
            &actor.organisation_id,
            &target.person_id,
            &target.permissions,
        )
        .await?;
    }
    sqlx::query(
        "INSERT INTO local_accounts (person_id, permissions) VALUES ($1, $2)
         ON CONFLICT (person_id) DO UPDATE SET permissions = excluded.permissions",
    )
    .bind(&target.person_id)
    .bind(permissions)
    .execute(connection)
    .await?;
    Ok(())
}
