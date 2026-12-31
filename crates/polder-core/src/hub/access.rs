//! Who from Hub gets in here, and with which permissions.

use std::{collections::HashMap, sync::Arc};

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, put},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{Connection, HubPerson, address, openid::Who, outgoing::Failure, shown};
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
        .route("/hub/old-passwords", delete(remove_old_passwords))
        .route("/hub/people", get(list))
        .route("/hub/people/{subject}", put(give_access))
}

#[derive(sqlx::FromRow)]
pub(super) struct Known {
    pub person_id: String,
    pub workspace_id: String,
    pub key: String,
    pub has_account: bool,
    pub permissions: Permissions,
    pub is_blocked: bool,
}

/// Looks only at who someone is there. A key, name or email that is the same proves
/// nothing.
pub(super) async fn find_known(
    connection: &mut PgConnection,
    hub_id: &str,
    subject: &str,
) -> Result<Option<Known>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id AS person_id, p.workspace_id, p.key,
            a.person_id IS NOT NULL AS has_account,
            a.permissions, l.blocked_at IS NOT NULL AS is_blocked
         FROM linked_people l
         JOIN people p ON p.id = l.person_id
         LEFT JOIN local_accounts a ON a.person_id = p.id
         WHERE l.hub_id = $1 AND l.subject = $2",
    )
    .bind(hub_id)
    .bind(subject)
    .fetch_optional(connection)
    .await
}

/// The caller knows that this is the same human. From now on their old password opens
/// nothing anymore, so it is deleted.
pub(super) async fn save_link(
    connection: &mut PgConnection,
    hub_id: &str,
    person_id: &str,
    who: &Who,
) -> Result<(), ApiError> {
    let known = find_known(connection, hub_id, &who.subject).await?;
    if known.is_some_and(|known| known.person_id != person_id) {
        return Err(ApiError::conflict(
            "already_linked",
            format!("{} belongs to another person here", who.name),
            "Sign in to Polder Hub as yourself and try again",
        ));
    }
    sqlx::query(
        "INSERT INTO linked_people (person_id, hub_id, subject) VALUES ($1, $2, $3)
         ON CONFLICT (person_id) DO UPDATE
         SET hub_id = excluded.hub_id, subject = excluded.subject, removed_at = NULL",
    )
    .bind(person_id)
    .bind(hub_id)
    .bind(&who.subject)
    .execute(&mut *connection)
    .await?;
    sqlx::query("UPDATE local_accounts SET password_hash = NULL WHERE person_id = $1")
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

#[derive(Serialize, sqlx::FromRow)]
struct Settings {
    connected_at: DateTime<Utc>,
    everyone_permissions: Option<Vec<String>>,
}

#[derive(sqlx::FromRow)]
struct Account {
    name: String,
    has_password: bool,
    is_linked: bool,
}

/// For the settings page.
async fn show(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    check_reader(&actor)?;
    let connection: Option<Settings> = sqlx::query_as(
        "SELECT c.connected_at, w.everyone_permissions FROM hub_connection c
         LEFT JOIN hub_workspaces w ON w.hub_id = c.hub_id AND w.workspace_id = $1",
    )
    .bind(&actor.workspace_id)
    .fetch_optional(&pool)
    .await?;
    let accounts: Vec<Account> = sqlx::query_as(
        "SELECT p.name, a.password_hash IS NOT NULL AS has_password,
            EXISTS (SELECT 1 FROM linked_people l JOIN hub_connection h ON h.hub_id = l.hub_id
                WHERE l.person_id = p.id) AS is_linked
         FROM local_accounts a JOIN people p ON p.id = a.person_id
         WHERE p.workspace_id = $1 ORDER BY p.name",
    )
    .bind(&actor.workspace_id)
    .fetch_all(&pool)
    .await?;
    let names = |wanted: fn(&Account) -> bool| -> Vec<&String> {
        let wanted = accounts.iter().filter(|account| wanted(account));
        wanted.map(|account| &account.name).collect()
    };
    Ok(Json(json!({
        "hub": shown(&sign_in)?,
        "connection": connection,
        // Whether they may connect this product again.
        "can_connect": can_connect(&pool, &actor).await?,
        // They have an account here and are not known in Hub.
        "not_linked": names(|account| !account.is_linked),
        // They can still show with an old password which account is theirs.
        "old_passwords": names(|account| account.has_password),
    })))
}

/// All permissions, in the workspace that connected this product.
async fn can_connect(pool: &PgPool, actor: &Actor) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM hub_connection h
         JOIN people p ON p.workspace_id = h.workspace_id
         JOIN local_accounts a ON a.person_id = p.id
         WHERE h.workspace_id = $1 AND p.key = $2 AND a.permissions IS NULL)",
    )
    .bind(&actor.workspace_id)
    .bind(&actor.person_key)
    .fetch_one(pool)
    .await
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
    let hub = Connection::require(&mut *transaction).await?;
    if let Some(names) = &new.permissions {
        // Always names, because "all" would make everybody an administrator.
        accounts::check_names(names, sign_in.product)?;
        manager.require_covers(&new.permissions)?;
    }
    let changed = sqlx::query(
        "UPDATE hub_workspaces SET everyone_permissions = $3
         WHERE hub_id = $1 AND workspace_id = $2",
    )
    .bind(&hub.hub_id)
    .bind(&actor.workspace_id)
    .bind(&new.permissions)
    .execute(&mut *transaction)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::not_found(
            "This workspace is not one of Polder Hub",
            "Sign in with Polder Hub and try again",
        ));
    }
    let details = json!({ "permissions": new.permissions });
    let hub = address(&sign_in)?;
    audit::record(&mut transaction, &actor, "hub.everyone", hub, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Who did not connect their account yet can only get in when someone gives them access.
async fn remove_old_passwords(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<StatusCode, ApiError> {
    actor.require_session("Only a person who is signed in can remove the old passwords")?;
    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    manager.require_all()?;
    let is_linked: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM linked_people l JOIN hub_connection h ON h.hub_id = l.hub_id
         WHERE l.person_id = $1)",
    )
    .bind(&manager.person_id)
    .fetch_one(&mut *transaction)
    .await?;
    if !is_linked {
        return Err(ApiError::conflict(
            "not_linked",
            "Your own account is not connected to Polder Hub yet",
            "Sign out, sign in with Polder Hub and try again",
        ));
    }
    let removed = sqlx::query(
        "UPDATE local_accounts SET password_hash = NULL
         WHERE password_hash IS NOT NULL
           AND person_id IN (SELECT id FROM people WHERE workspace_id = $1)",
    )
    .bind(&actor.workspace_id)
    .execute(&mut *transaction)
    .await?
    .rows_affected();
    let details = json!({ "removed": removed });
    let person = actor.person()?;
    audit::record(
        &mut transaction,
        &actor,
        "old_passwords.removed",
        person,
        details,
    )
    .await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Asks Hub, so this is not on the way of anything that must work without it. Only the
/// people of the Hub workspace that belongs to the workspace here.
async fn people_in_hub(
    pool: &PgPool,
    sign_in: &SignIn,
    workspace_id: &str,
) -> Result<(Connection, Vec<HubPerson>), ApiError> {
    let hub = Connection::require(pool).await?;
    let theirs: Option<String> = sqlx::query_scalar(
        "SELECT hub_workspace_id FROM hub_workspaces WHERE hub_id = $1 AND workspace_id = $2",
    )
    .bind(&hub.hub_id)
    .bind(workspace_id)
    .fetch_optional(pool)
    .await?;
    let mut people = hub
        .people(address(sign_in)?)
        .await
        .map_err(Failure::into_error)?;
    people.retain(|person| Some(&person.workspace_id) == theirs.as_ref());
    Ok((hub, people))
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
    let (hub, people) = people_in_hub(&pool, &sign_in, &actor.workspace_id).await?;
    let here: Vec<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT p.key, l.subject, a.person_id IS NOT NULL
         FROM people p
         LEFT JOIN linked_people l ON l.person_id = p.id AND l.hub_id = $2
         LEFT JOIN local_accounts a ON a.person_id = p.id
         WHERE p.workspace_id = $1",
    )
    .bind(&actor.workspace_id)
    .bind(&hub.hub_id)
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
    let (hub, people) = people_in_hub(&pool, &sign_in, &actor.workspace_id).await?;
    let person = people.into_iter().find(|person| person.subject == subject);
    let person = person.ok_or_else(|| {
        ApiError::not_found(
            "This person is not in Polder Hub",
            "Look up the subject with GET /v1/hub/people",
        )
    })?;
    let who = Who {
        subject: person.subject,
        name: person.name,
        login: person.key,
        workspace_id: person.workspace_id,
        // Only for signing in.
        workspace: String::new(),
        admin: false,
    };

    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    manager.require_manage()?;
    manager.require_covers(&permissions)?;
    let connection = &mut transaction;
    let known = find_known(connection, &hub.hub_id, &subject).await?;
    let (person_id, key) = match (known, new.same_as) {
        (Some(known), None) => (known.person_id, known.key),
        (Some(_), Some(_)) => {
            return Err(ApiError::conflict(
                "already_linked",
                format!("{} is connected to a person here already", who.name),
                "Leave out same_as to change what they may do",
            ));
        }
        (None, Some(key)) => {
            let found = accounts::find_target(connection, &actor, &manager, &key).await?;
            check_not_linked(connection, &hub, &found.person_id).await?;
            save_link(connection, &hub.hub_id, &found.person_id, &who).await?;
            (found.person_id, key)
        }
        (None, None) => {
            let is_taken: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM people WHERE workspace_id = $1 AND key = $2)",
            )
            .bind(&actor.workspace_id)
            .bind(&who.login)
            .fetch_one(&mut **connection)
            .await?;
            if is_taken && !new.someone_new {
                return Err(ApiError::conflict(
                    "same_key",
                    format!("There is a person {:?} here already", who.login),
                    "Send same_as with that key when this is the same person, or \
                     \"someone_new\": true when it is somebody else",
                ));
            }
            let workspace = &actor.workspace_id;
            let (person_id, key) =
                people::add_with_free_key(connection, workspace, &who.login, &who.name).await?;
            save_link(connection, &hub.hub_id, &person_id, &who).await?;
            (person_id, key)
        }
    };
    save_permissions(connection, &actor, &manager, &key, &permissions).await?;
    sqlx::query("UPDATE linked_people SET removed_at = NULL WHERE person_id = $1")
        .bind(&person_id)
        .execute(&mut **connection)
        .await?;
    let details = json!({ "permissions": accounts::to_names(&permissions), "as": who.login });
    audit::record(connection, &actor, "access.given", &key, details).await?;
    transaction.commit().await?;
    Ok(Json(json!({ "key": key })))
}

/// One person here is one person there.
async fn check_not_linked(
    connection: &mut PgConnection,
    hub: &Connection,
    person_id: &str,
) -> Result<(), ApiError> {
    let is_linked: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM linked_people WHERE person_id = $1 AND hub_id = $2)",
    )
    .bind(person_id)
    .bind(&hub.hub_id)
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
            &actor.workspace_id,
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
