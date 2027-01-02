//! The routes on tokens, and those for the servers of the products.

use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::Utc;
use polder_core::{
    accounts::{self, Manager},
    audit,
    auth::{self, Actor, ActorKind, NewToken},
    domain::Name,
    error::ApiError,
    http::Body,
    hub::{SharedTokens, Used},
    limits,
    sign_in::SignIn,
    suite::permissions,
    workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::store;
use crate::products::refused;

const MANAGE: &str = "accounts:write";
const HUB: &str = "hub";
const DEFAULT_DAYS: i32 = 90;
const MAX_DAYS: i32 = 365;

/// A product that a token can be for, and what whoever asks can give there.
#[derive(Serialize)]
struct Available {
    id: &'static str,
    name: &'static str,
    permissions: Vec<&'static str>,
}

/// Hub and the products of this installation.
fn installed(sign_in: &SignIn) -> impl Iterator<Item = (&'static str, &'static str)> {
    sign_in
        .products()
        .iter()
        .filter(|product| product.key() == HUB || product.url().is_some())
        .map(|product| (product.key(), product.name()))
}

fn available(sign_in: &SignIn, actor: &Actor) -> Vec<Available> {
    let is_admin = actor.require(MANAGE).is_ok();
    installed(sign_in)
        .map(|(id, name)| Available {
            id,
            name,
            permissions: permissions::of(id)
                .iter()
                .copied()
                .filter(|permission| match id {
                    HUB => actor.require(permission).is_ok(),
                    _ => is_admin || *permission != MANAGE,
                })
                .collect(),
        })
        .collect()
}

/// A token sees only itself, because it must not learn more than its permissions
/// allow. The exception is a personal one that may manage accounts. Someone who is
/// signed in also sees those of the services of workspaces that they are an admin of.
pub(super) async fn list(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    let mut connection = pool.acquire().await?;
    let sees_all = actor.kind != ActorKind::Service && actor.require(MANAGE).is_ok();
    let managed = if actor.is_session {
        store::administers(&mut connection, &actor).await?
    } else {
        Vec::new()
    };
    let tokens = store::list(&mut connection, &actor, sees_all, &managed, false).await?;
    let revoked = store::list(&mut connection, &actor, sees_all, &managed, true).await?;
    // For the screens: what they can ask for, and where a service can be.
    let everywhere = actor.is_session && actor.require(MANAGE).is_ok();
    let service_workspaces: Vec<String> = workspaces::list(&mut connection, &actor)
        .await?
        .into_iter()
        .filter(|workspace| !workspace.archived && (everywhere || managed.contains(&workspace.id)))
        .map(|workspace| workspace.key)
        .collect();
    Ok(Json(json!({
        "items": tokens,
        "next_cursor": null,
        "revoked": revoked,
        "products": available(&sign_in, &actor),
        "service_workspaces": service_workspaces,
    })))
}

/// There is no field for the person, because that is always who makes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct New {
    name: String,
    kind: ActorKind,
    /// The permissions in each product that it works on.
    products: BTreeMap<String, Vec<String>>,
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

/// Only installed products, and only their permissions, each once. Always names, so
/// that a later version does not silently give a token more.
fn check_products(
    sign_in: &SignIn,
    asked: BTreeMap<String, Vec<String>>,
) -> Result<BTreeMap<String, Vec<String>>, ApiError> {
    let ids: Vec<&str> = installed(sign_in).map(|(id, _)| id).collect();
    let some_of = || format!("Send some of these: {}", ids.join(", "));
    if asked.is_empty() {
        return Err(ApiError::invalid("There are no products", some_of()));
    }
    let mut checked = BTreeMap::new();
    for (product, mut names) in asked {
        if !ids.contains(&product.as_str()) {
            return Err(ApiError::invalid(
                format!("There is no product {product:?}"),
                some_of(),
            ));
        }
        let known = permissions::of(&product);
        let some_of = || format!("Send some of these for {product}: {}", known.join(", "));
        names.sort();
        names.dedup();
        if let Some(name) = names.iter().find(|name| !known.contains(&name.as_str())) {
            return Err(ApiError::invalid(
                format!("There is no permission {name:?}"),
                some_of(),
            ));
        }
        if names.is_empty() {
            return Err(ApiError::invalid("There are no permissions", some_of()));
        }
        checked.insert(product, names);
    }
    Ok(checked)
}

pub(super) async fn make(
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
    let mut products = check_products(&sign_in, new.products)?;
    let hub = products.remove(HUB);
    let is_service = new.kind == ActorKind::Service;

    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    // In the products an admin has everything, and a member all but managing accounts.
    let gives_manage = products
        .values()
        .any(|names| names.iter().any(|name| name == MANAGE));
    if gives_manage && manager.require_manage().is_err() {
        return Err(accounts::more_than_you_have());
    }
    if let Some(names) = &hub {
        if is_service {
            manager.require_manage()?;
        }
        manager.require_covers(&Some(names.clone()))?;
    }
    let workspace_id = if is_service && !products.is_empty() {
        let asked = new.workspace.as_deref();
        Some(workspace_of_new(&mut transaction, &actor, &manager, asked).await?)
    } else if new.workspace.is_some() {
        return Err(ApiError::invalid(
            "Only a token of a service for a product has a workspace",
            "Leave workspace out. This token can do what the person can",
        ));
    } else {
        None
    };
    let workspace_id = workspace_id.as_deref();
    let person_key = (!is_service).then_some(person);
    // So the list stays clear, and sending the same again after a lost answer does
    // not leave a working token behind that nobody knows about.
    if store::is_name_taken(
        &mut transaction,
        &actor.organisation_id,
        person_key,
        name,
        workspace_id,
        None,
    )
    .await?
    {
        return Err(name_taken(name));
    }
    let token = NewToken {
        organisation_id: &actor.organisation_id,
        name,
        kind: new.kind,
        person_key,
        permissions: hub.as_deref().unwrap_or_default(),
        workspace_id,
    };
    let (id, secret) =
        auth::create_api_token(&mut transaction, token, days, &manager.person_id).await?;
    store::save_products(&mut transaction, &id, hub.is_some(), &products).await?;
    let token = find(&mut transaction, &actor.organisation_id, &id).await?;
    let details = json!({
        "name": token.name,
        "kind": token.kind,
        "products": token.products,
        "expires_at": token.expires_at,
        "workspace": token.workspace,
    });
    audit::record(&mut transaction, &actor, "token.made", &id, details).await?;
    transaction.commit().await?;
    let answer = json!({ "secret": secret, "token": token });
    Ok((StatusCode::CREATED, Json(answer)))
}

fn name_taken(name: &str) -> ApiError {
    ApiError::conflict(
        "name_taken",
        format!("There is already a token named {name:?}"),
        "Choose another name, or revoke that one first",
    )
}

async fn find(
    connection: &mut PgConnection,
    organisation_id: &str,
    id: &str,
) -> Result<store::Token, ApiError> {
    let token = store::find(connection, organisation_id, id).await?;
    token.ok_or_else(|| unknown(id))
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no token {id:?}"),
        "It may be revoked already. Look up the id with GET /v1/tokens",
    )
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
        let managed = store::administers(connection, actor).await?;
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

pub(super) async fn revoke(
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
        check_may_change(&mut transaction, &actor, &manager, &token).await?;
        (transaction, token)
    } else {
        let (mut transaction, manager) =
            accounts::begin_managing(&pool, &actor, sign_in.product).await?;
        let token = find(&mut transaction, &actor.organisation_id, &id).await?;
        manager.require_covers(&Some(token.permissions.clone()))?;
        (transaction, token)
    };
    store::revoke(&mut transaction, &id).await?;
    let details = json!({ "name": token.name, "kind": token.kind, "person": token.person });
    audit::record(&mut transaction, &actor, "token.revoked", &id, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// For someone who is signed in: their own, and those that they manage.
async fn check_may_change(
    connection: &mut PgConnection,
    actor: &Actor,
    manager: &Manager,
    token: &store::Token,
) -> Result<(), ApiError> {
    if token.person == actor.person_key {
        return Ok(());
    }
    let is_service = token.kind == ActorKind::Service;
    let mine = is_service
        && store::administers(connection, actor)
            .await?
            .iter()
            .any(|managed| Some(managed) == token.workspace_id.as_ref());
    if !mine {
        // A token of a service of another workspace is not there for them.
        if is_service && manager.require_manage().is_err() {
            return Err(unknown(&token.id));
        }
        manager.require_manage()?;
    }
    manager.require_covers(&Some(token.permissions.clone()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Renamed {
    name: String,
}

pub(super) async fn rename(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(id): Path<String>,
    Body(renamed): Body<Renamed>,
) -> Result<Json<store::Token>, ApiError> {
    actor.require_session("Only a person who is signed in can rename a token")?;
    let name = Name::parse("name", &renamed.name)?;
    let name = name.as_str();
    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    let token = find(&mut transaction, &actor.organisation_id, &id).await?;
    check_may_change(&mut transaction, &actor, &manager, &token).await?;
    if store::is_name_taken(
        &mut transaction,
        &actor.organisation_id,
        token.person.as_deref(),
        name,
        token.workspace_id.as_deref(),
        Some(&id),
    )
    .await?
    {
        return Err(name_taken(name));
    }
    store::rename(&mut transaction, &id, name).await?;
    let details = json!({ "name": name, "was": token.name, "person": token.person });
    audit::record(&mut transaction, &actor, "token.renamed", &id, details).await?;
    let token = find(&mut transaction, &actor.organisation_id, &id).await?;
    transaction.commit().await?;
    Ok(Json(token))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Regenerated {
    /// As when a token is made.
    expires_in_days: Option<Expiry>,
}

/// A new secret for a token, with a new end. Not a `POST`, because the answer to one is
/// kept for retries and the secret must not be.
pub(super) async fn regenerate(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(id): Path<String>,
    Body(new): Body<Regenerated>,
) -> Result<Json<Value>, ApiError> {
    // Otherwise a stolen token could get a secret that nobody else knows.
    actor.require_session("Only a person who is signed in can regenerate a token")?;
    let days = days(new.expires_in_days)?;
    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    let token = find(&mut transaction, &actor.organisation_id, &id).await?;
    check_may_change(&mut transaction, &actor, &manager, &token).await?;
    if token.kind == ActorKind::Service {
        if token.works_here {
            manager.require_manage()?;
        }
        if let Some(key) = &token.workspace {
            let workspace = workspaces::find(&mut transaction, &actor, key).await?;
            workspaces::check_open(&workspace)?;
        }
    } else if token.person != actor.person_key {
        // Whoever has the secret can act as that person.
        return Err(ApiError::forbidden(
            "not_your_token",
            "Only the person that this token acts as can regenerate it",
            "Ask them, or revoke the token",
        ));
    }
    // An expired token gave up its name and its place in the limit.
    if store::is_name_taken(
        &mut transaction,
        &actor.organisation_id,
        token.person.as_deref(),
        &token.name,
        token.workspace_id.as_deref(),
        Some(&id),
    )
    .await?
    {
        return Err(name_taken(&token.name));
    }
    let had_expired = token.expires_at.is_some_and(|at| at <= Utc::now());
    let secret = auth::replace_secret(&mut transaction, &id, days).await?;
    if had_expired {
        limits::refuse_over(&mut transaction, &limits::TOKENS, &[&actor.organisation_id]).await?;
    }
    let token = find(&mut transaction, &actor.organisation_id, &id).await?;
    let details = json!({
        "name": token.name,
        "person": token.person,
        "expires_at": token.expires_at,
    });
    audit::record(&mut transaction, &actor, "token.regenerated", &id, details).await?;
    transaction.commit().await?;
    Ok(Json(json!({ "secret": secret, "token": token })))
}

/// For the server of a product, which keeps a copy of them.
pub(super) async fn for_product(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Path(product): Path<String>,
) -> Result<Response, ApiError> {
    if let Some(answer) = refused(&sign_in, &headers)? {
        return Ok(answer);
    }
    let tokens = store::for_product(&pool, &product).await?;
    Ok(Json(SharedTokens { tokens }).into_response())
}

/// For the server of a product, which says when its copies were used.
pub(super) async fn used(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Path(product): Path<String>,
    Body(used): Body<Vec<Used>>,
) -> Result<Response, ApiError> {
    if let Some(answer) = refused(&sign_in, &headers)? {
        return Ok(answer);
    }
    store::save_use(&pool, &product, &used).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
