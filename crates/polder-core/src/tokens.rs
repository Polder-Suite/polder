//! API tokens: who has which, making one and revoking it.
//!
//! Someone who is signed in manages the tokens that act as themselves. Nobody makes
//! one for another person, because whoever has it can act as that person.
//!
//! A token of a service is of one workspace. Organisation admins manage all of them, and
//! an admin of a workspace those of theirs.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{
    access,
    accounts::{self, MANAGE, Manager},
    audit,
    auth::{self, Actor, ActorKind, NewToken},
    domain::Name,
    error::ApiError,
    http::Body,
    sign_in::SignIn,
    workspaces,
};

const DEFAULT_DAYS: i32 = 90;
const MAX_DAYS: i32 = 365;

/// Making a token is a `PUT` and not a `POST` on purpose. With an `Idempotency-Key`
/// the answer to a `POST` is stored, and that would keep the secret.
pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/tokens", get(list).put(make))
        .route("/tokens/{id}", delete(revoke))
}

/// Has no secret and no hash, so that it is safe to show.
#[derive(Serialize, sqlx::FromRow)]
struct Token {
    id: String,
    name: String,
    kind: ActorKind,
    /// The key of the person, or of the person an agent acts for.
    person: Option<String>,
    person_name: Option<String>,
    /// What it can do now. Less than it was made with when the account has less.
    permissions: Vec<String>,
    /// Empty for a token from the command line.
    made_by: Option<String>,
    created_at: DateTime<Utc>,
    /// Empty when it never expires.
    expires_at: Option<DateTime<Utc>>,
    /// Up to an hour too early.
    last_used_at: Option<DateTime<Utc>>,
    /// The key of the only workspace of a token of a service. Not in Hub.
    workspace: Option<String>,
    #[serde(skip)]
    workspace_id: Option<String>,
}

macro_rules! select_tokens {
    () => {
        "SELECT id, name, kind, person_key AS person, person_name, permissions, made_by,
            created_at, expires_at, last_used_at, workspace_id,
            (SELECT key FROM workspaces w WHERE w.id = api_tokens.workspace_id) AS workspace
         FROM api_tokens"
    };
}

/// A token sees only itself, because it must not learn more than its permissions
/// allow. The exception is a personal one that may manage accounts. Someone who is
/// signed in also sees those of the services of workspaces that they are an admin of.
async fn list(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    let mut connection = pool.acquire().await?;
    let sees_all = actor.kind == ActorKind::Person && actor.require(MANAGE).is_ok();
    let is_hub = sign_in.product.is_hub();
    let managed = if actor.is_session && !is_hub {
        access::administers(
            &mut connection,
            &actor.organisation_id,
            actor.person_key.as_deref(),
        )
        .await?
    } else {
        Vec::new()
    };
    let tokens: Vec<Token> = sqlx::query_as(concat!(
        select_tokens!(),
        " WHERE organisation_id = $1 AND ($2 OR id = $3 OR ($4 AND person_key = $5)
            OR (kind = 'service' AND workspace_id = ANY ($6)))
         ORDER BY created_at DESC, id DESC"
    ))
    .bind(&actor.organisation_id)
    .bind(sees_all)
    .bind(&actor.token_id)
    .bind(actor.is_session)
    .bind(&actor.person_key)
    .bind(&managed)
    .fetch_all(&mut *connection)
    .await?;
    let mut answer = json!({ "items": tokens, "next_cursor": null });
    if is_hub {
        for token in answer["items"].as_array_mut().into_iter().flatten() {
            token["workspace"] = Value::Null;
        }
    } else {
        // For the screens: where they can make a token of a service.
        let everywhere = actor.is_session && actor.require(MANAGE).is_ok();
        let keys: Vec<String> = workspaces::list(&mut connection, &actor)
            .await?
            .into_iter()
            .filter(|workspace| {
                !workspace.archived && (everywhere || managed.contains(&workspace.id))
            })
            .map(|workspace| workspace.key)
            .collect();
        answer["service_workspaces"] = json!(keys);
    }
    Ok(Json(answer))
}

async fn find(
    connection: &mut PgConnection,
    organisation_id: &str,
    id: &str,
) -> Result<Token, ApiError> {
    let token: Option<Token> = sqlx::query_as(concat!(
        select_tokens!(),
        " WHERE organisation_id = $1 AND id = $2"
    ))
    .bind(organisation_id)
    .bind(id)
    .fetch_optional(connection)
    .await?;
    token.ok_or_else(|| unknown(id))
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no token {id:?}"),
        "It may be revoked already. Look up the id with GET /v1/tokens",
    )
}

/// There is no field for the person, because that is always who makes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct New {
    name: String,
    kind: ActorKind,
    permissions: Vec<String>,
    /// Leaving it out, or an empty value, must not give a token that never expires.
    expires_in_days: Option<Expiry>,
    /// The key of the workspace of a token of a service. Left out is the only one that
    /// the sender can make one for.
    workspace: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Expiry {
    Days(i32),
    Word(String),
}

/// `None` is a token that never expires.
fn days(expiry: Option<Expiry>) -> Result<Option<i32>, ApiError> {
    match expiry {
        None => Ok(Some(DEFAULT_DAYS)),
        Some(Expiry::Days(days)) if (1..=MAX_DAYS).contains(&days) => Ok(Some(days)),
        Some(Expiry::Word(word)) if word == "never" => Ok(None),
        Some(_) => Err(ApiError::invalid(
            "The value of expires_in_days is not valid",
            format!("Send 1 to {MAX_DAYS}, or \"never\""),
        )),
    }
}

async fn make(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(new): Body<New>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    // Otherwise a stolen token could make one that lives on after it is revoked.
    actor.require_session("Only a person who is signed in can make a token")?;
    let person = actor.person()?;
    let name = Name::parse("name", &new.name)?;
    let name = name.as_str();
    let days = days(new.expires_in_days)?;
    let mut names = new.permissions;
    names.sort();
    names.dedup();
    // Always names, so that a later version does not silently give a token more.
    accounts::check_names(&names, sign_in.product)?;

    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    let workspace = match (new.kind, sign_in.product.is_hub()) {
        (ActorKind::Service, false) => Some(
            workspace_of_new(&mut transaction, &actor, &manager, new.workspace.as_deref()).await?,
        ),
        _ if new.workspace.is_some() => {
            return Err(ApiError::invalid(
                "Only a token of a service has a workspace",
                "Leave workspace out. This token can do what the person can",
            ));
        }
        (ActorKind::Service, true) => {
            manager.require_manage()?;
            None
        }
        _ => None,
    };
    let workspace_id = workspace.as_deref();
    manager.require_covers(&Some(names.clone()))?;
    let person_key = (new.kind != ActorKind::Service).then_some(person);
    // So the list stays clear, and sending the same again after a lost answer does
    // not leave a working token behind that nobody knows about.
    let is_taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM api_tokens
         WHERE organisation_id = $1 AND person_key IS NOT DISTINCT FROM $2 AND name = $3
           AND workspace_id IS NOT DISTINCT FROM $4
           AND (expires_at IS NULL OR expires_at > now()))",
    )
    .bind(&actor.organisation_id)
    .bind(person_key)
    .bind(name)
    .bind(workspace_id)
    .fetch_one(&mut *transaction)
    .await?;
    if is_taken {
        return Err(ApiError::conflict(
            "name_taken",
            format!("There is already a token named {name:?}"),
            "Choose another name, or revoke that one first",
        ));
    }
    let token = NewToken {
        organisation_id: &actor.organisation_id,
        name,
        kind: new.kind,
        person_key,
        permissions: &names,
        workspace_id,
    };
    let (id, secret) =
        auth::create_api_token(&mut transaction, token, days, &manager.person_id).await?;
    let token = find(&mut transaction, &actor.organisation_id, &id).await?;
    let details = json!({
        "name": token.name,
        "kind": token.kind,
        "permissions": token.permissions,
        "expires_at": token.expires_at,
        "workspace": token.workspace,
    });
    audit::record(&mut transaction, &actor, "token.made", &id, details).await?;
    transaction.commit().await?;
    let answer = json!({ "secret": secret, "token": token });
    Ok((StatusCode::CREATED, Json(answer)))
}

/// The id of the workspace of a new token of a service. Organisation admins can choose
/// any, and others one that they are an admin of. Nothing new goes into an archived one.
async fn workspace_of_new(
    connection: &mut PgConnection,
    actor: &Actor,
    manager: &Manager,
    asked: Option<&str>,
) -> Result<String, ApiError> {
    let managed = if manager.require_manage().is_ok() {
        None
    } else {
        let managed = access::administers(
            connection,
            &actor.organisation_id,
            actor.person_key.as_deref(),
        )
        .await?;
        if managed.is_empty() {
            manager.require_manage()?;
        }
        Some(managed)
    };
    let may = |id: &str| {
        managed
            .as_ref()
            .is_none_or(|ids| ids.iter().any(|m| m == id))
    };
    if let Some(key) = asked {
        let workspace = workspaces::find(connection, actor, key).await?;
        if !may(&workspace.id) {
            return Err(ApiError::forbidden(
                "not_a_workspace_admin",
                format!("You are not an admin of the workspace {key}"),
                "Ask an admin of the workspace or of your organisation",
            ));
        }
        workspaces::check_open(&workspace)?;
        return Ok(workspace.id);
    }
    let mut choice = workspaces::list(connection, actor).await?;
    choice.retain(|workspace| !workspace.archived && may(&workspace.id));
    match choice.as_slice() {
        [only] => Ok(only.id.clone()),
        _ => Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "workspace_required",
            "Say which workspace this token is for",
            "Send workspace with a key of GET /v1/workspaces",
        )),
    }
}

async fn revoke(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let (mut transaction, token) = if id == actor.token_id {
        // Every token may end itself, also when its person has no account.
        let mut transaction = pool.begin().await?;
        let token = find(&mut transaction, &actor.organisation_id, &id).await?;
        (transaction, token)
    } else if actor.is_session {
        let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
        let token = find(&mut transaction, &actor.organisation_id, &id).await?;
        if token.person != actor.person_key {
            let mine = token.kind == ActorKind::Service
                && !sign_in.product.is_hub()
                && access::administers(
                    &mut transaction,
                    &actor.organisation_id,
                    actor.person_key.as_deref(),
                )
                .await?
                .iter()
                .any(|managed| Some(managed) == token.workspace_id.as_ref());
            if !mine {
                // A token of a service of another workspace is not there for them.
                if token.kind == ActorKind::Service
                    && !sign_in.product.is_hub()
                    && manager.require_manage().is_err()
                {
                    return Err(unknown(&id));
                }
                manager.require_manage()?;
            }
            manager.require_covers(&Some(token.permissions.clone()))?;
        }
        (transaction, token)
    } else {
        let (mut transaction, manager) =
            accounts::begin_managing(&pool, &actor, sign_in.product).await?;
        let token = find(&mut transaction, &actor.organisation_id, &id).await?;
        manager.require_covers(&Some(token.permissions.clone()))?;
        (transaction, token)
    };
    sqlx::query("UPDATE tokens SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(&id)
        .execute(&mut *transaction)
        .await?;
    let details = json!({ "name": token.name, "kind": token.kind, "person": token.person });
    audit::record(&mut transaction, &actor, "token.revoked", &id, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
