//! Signing in with Polder Hub, over OpenID Connect.
//!
//! Hub decides who someone is. What they may do stays in this product. Sessions, tokens
//! and workers never wait for Hub: only signing in and giving access do. Hub knows this
//! product by its id and `SUITE_SECRET`, so there is nothing to set up.

mod access;
mod flow;
mod openid;
mod outgoing;
mod tokens;

pub use flow::Flow;
pub use openid::HubClaims;
pub use outgoing::call;
pub use tokens::{SharedPerson, SharedToken, SharedTokens, Used};

use std::{collections::HashSet, sync::Arc, time::Duration};

use axum::{Extension, Json, Router, extract::State, routing::post};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgExecutor, PgPool};
use tracing::Instrument;

use self::outgoing::{Caller, Failure};
use crate::{
    audit,
    auth::Actor,
    config::{SuiteSecret, is_protected},
    erasure,
    error::ApiError,
    server::Product,
    sign_in::SignIn,
    theme::{self, Theme},
    workspaces::{self, Answer},
};

const NAME: &str = "Polder Hub";
const BLOCKED_CHECK_START_SECONDS: u64 = 10;
const BLOCKED_CHECK_EVERY_SECONDS: u64 = 120;
/// How long a browser waits for the copy of the workspaces. It goes on after that.
const REFRESH_WAIT: Duration = Duration::from_secs(3);

/// Need a session or a token.
pub(crate) fn routes() -> Router<PgPool> {
    access::routes().route("/hub/refresh", post(post_refresh))
}

/// For someone who is not signed in yet.
pub(crate) fn public_routes() -> Router<PgPool> {
    flow::public_routes()
}

/// Says in the log what whoever starts the server must know.
pub(crate) fn prepare(sign_in: &SignIn) {
    // Then nothing goes over the network.
    if sign_in.local_hub().is_some() {
        return;
    }
    let hub = sign_in.hub_url().unwrap_or_default();
    if !is_protected(hub) {
        tracing::warn!(
            "HUB_URL is {hub}, which is not encrypted. Someone on the network between can \
             read SUITE_SECRET and change who signs in. Use https, or only a network that \
             you trust."
        );
    }
}

/// From `HUB_URL`. Every server has one, only a test can leave it out.
fn address(sign_in: &SignIn) -> Result<&str, ApiError> {
    sign_in
        .hub_url()
        .ok_or_else(|| ApiError::internal("HUB_URL is not set"))
}

/// Safe to show to everybody, also before they sign in.
fn shown(sign_in: &SignIn) -> Result<Value, ApiError> {
    Ok(json!({ "name": NAME, "address": address(sign_in)? }))
}

/// Hub as this product knows it.
#[derive(Clone, Copy)]
struct Hub<'a> {
    address: &'a str,
    client_id: &'static str,
    secret: &'a SuiteSecret,
    /// Its router, when it runs in this program.
    local: Option<&'a Router>,
}

impl<'a> Hub<'a> {
    fn of(sign_in: &'a SignIn) -> Result<Self, ApiError> {
        Ok(Self {
            address: address(sign_in)?,
            client_id: sign_in.product.id(),
            secret: sign_in.suite_secret()?,
            local: sign_in.local_hub(),
        })
    }

    fn caller(&self) -> Result<Caller, Failure> {
        Ok(Caller::new(self.address)?.or_local(self.local))
    }
}

/// The organisation here for one in Hub.
#[derive(sqlx::FromRow)]
struct HubOrganisation {
    organisation_id: String,
    /// With these everybody of that organisation gets in.
    everyone_permissions: Option<Vec<String>>,
}

async fn find_organisation(
    database: impl PgExecutor<'_>,
    hub_organisation_id: &str,
) -> Result<Option<HubOrganisation>, sqlx::Error> {
    sqlx::query_as(
        "SELECT organisation_id, everyone_permissions FROM hub_organisations
         WHERE hub_organisation_id = $1",
    )
    .bind(hub_organisation_id)
    .fetch_optional(database)
    .await
}

/// Someone in Hub, as Hub tells it to this product.
#[derive(Deserialize, Serialize)]
struct HubPerson {
    subject: String,
    key: String,
    name: String,
    /// Their organisation in Hub. Only used here, so the screens do not get it.
    #[serde(skip_serializing)]
    organisation_id: String,
    #[serde(default)]
    blocked: bool,
    /// Deleted their account. A Hub from before that leaves it out. The screens never get
    /// someone who did.
    #[serde(default, skip_serializing)]
    deleted: bool,
}

#[derive(Deserialize)]
struct HubPeople {
    people: Vec<HubPerson>,
    /// The ids of the organisations in Hub that are deleted.
    #[serde(default)]
    deleted_organisations: Vec<String>,
}

/// Everybody in Hub, of all organisations, also people without access here, and what
/// is deleted there.
async fn people(caller: Caller, secret: &SuiteSecret) -> Result<HubPeople, Failure> {
    caller.get("/v1/suite/people", secret.reveal()).await
}

#[derive(sqlx::FromRow)]
struct LinkedState {
    person_id: String,
    organisation_id: String,
    key: String,
    subject: String,
    is_blocked: bool,
}

/// Checks Hub for deleted and blocked people. Deletes here what was deleted there, and
/// revokes the sessions and personal/agent tokens of blocked people. Does nothing if Hub
/// is unreachable or refuses the secret. Returns how many people are newly blocked.
pub async fn check_people(
    pool: &PgPool,
    product: &Product,
    address: &str,
    secret: &SuiteSecret,
) -> Result<usize, String> {
    let caller = Caller::new(address).map_err(|e| e.to_string())?;
    apply_people(pool, product, people(caller, secret).await).await
}

/// Each deletion on its own, so that one that fails does not hold up the others. Hub
/// keeps naming what was deleted, so the next check tries again.
async fn apply_deleted(
    pool: &PgPool,
    product: &Product,
    organisations: &[String],
    subjects: &[&str],
) -> Result<(), sqlx::Error> {
    let mut failed = Ok(());
    let gone: Vec<String> = sqlx::query_scalar(
        "SELECT organisation_id FROM hub_organisations WHERE hub_organisation_id = ANY ($1)",
    )
    .bind(organisations)
    .fetch_all(pool)
    .await?;
    for organisation_id in gone {
        let mut transaction = pool.begin().await?;
        match erasure::organisation(&mut transaction, &product.erasure, &organisation_id).await {
            Ok(()) => transaction.commit().await?,
            Err(error) => failed = Err(error),
        }
    }
    let linked: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.organisation_id, p.id FROM linked_people l
         JOIN people p ON p.id = l.person_id
         WHERE l.subject = ANY ($1) AND p.deleted_at IS NULL
         ORDER BY p.organisation_id, p.id",
    )
    .bind(subjects)
    .fetch_all(pool)
    .await?;
    for (organisation_id, person_id) in linked {
        let mut transaction = pool.begin().await?;
        let erase = &product.erasure;
        match erasure::person(&mut transaction, erase, &organisation_id, &person_id).await {
            Ok(()) => transaction.commit().await?,
            Err(error) => failed = Err(error),
        }
    }
    // Also of those who never signed in here: the copy of roles and themes names them.
    for statement in [
        "DELETE FROM workspace_members WHERE subject = ANY ($1)",
        "DELETE FROM organisation_admins WHERE subject = ANY ($1)",
        "DELETE FROM themes WHERE subject = ANY ($1)",
    ] {
        sqlx::query(statement).bind(subjects).execute(pool).await?;
    }
    failed
}

async fn apply_people(
    pool: &PgPool,
    product: &Product,
    found: Result<HubPeople, Failure>,
) -> Result<usize, String> {
    let found = found.map_err(|e| e.to_string())?;
    let deleted: Vec<&str> = found
        .people
        .iter()
        .filter(|person| person.deleted)
        .map(|person| person.subject.as_str())
        .collect();
    apply_deleted(pool, product, &found.deleted_organisations, &deleted)
        .await
        .map_err(|e| e.to_string())?;
    let people = found.people;
    if people.is_empty() {
        tracing::warn!("Polder Hub returned no people; keeping existing sessions");
        return Ok(0);
    }
    let blocked: HashSet<&str> = people
        .iter()
        .filter(|person| person.blocked)
        .map(|person| person.subject.as_str())
        .collect();
    let known: HashSet<&str> = people
        .iter()
        .map(|person| person.subject.as_str())
        .collect();

    let mut transaction = pool.begin().await.map_err(|e| e.to_string())?;
    let linked: Vec<LinkedState> = sqlx::query_as(
        "SELECT l.person_id, p.organisation_id, p.key, l.subject, l.blocked_at IS NOT NULL AS is_blocked
         FROM linked_people l
         JOIN people p ON p.id = l.person_id",
    )
    .fetch_all(&mut *transaction)
    .await
    .map_err(|e| e.to_string())?;

    let mut newly_blocked = 0usize;
    for person in linked {
        if blocked.contains(person.subject.as_str()) {
            if !person.is_blocked {
                sqlx::query("UPDATE linked_people SET blocked_at = now() WHERE person_id = $1")
                    .bind(&person.person_id)
                    .execute(&mut *transaction)
                    .await
                    .map_err(|e| e.to_string())?;
                // Service tokens have no person_key and stay working.
                let revoked: Vec<bool> = sqlx::query_scalar(
                    "UPDATE tokens SET revoked_at = now()
                     WHERE organisation_id = $1 AND person_key = $2 AND revoked_at IS NULL
                     RETURNING is_session",
                )
                .bind(&person.organisation_id)
                .bind(&person.key)
                .fetch_all(&mut *transaction)
                .await
                .map_err(|e| e.to_string())?;
                let tokens_revoked = revoked.iter().filter(|is_session| !**is_session).count();
                audit::record_server(
                    &mut transaction,
                    &person.organisation_id,
                    "person.blocked_by_hub",
                    &person.key,
                    json!({ "tokens_revoked": tokens_revoked }),
                )
                .await
                .map_err(|e| e.to_string())?;
                newly_blocked += 1;
            }
        } else if known.contains(person.subject.as_str()) && person.is_blocked {
            sqlx::query("UPDATE linked_people SET blocked_at = NULL WHERE person_id = $1")
                .bind(&person.person_id)
                .execute(&mut *transaction)
                .await
                .map_err(|e| e.to_string())?;
            audit::record_server(
                &mut transaction,
                &person.organisation_id,
                "person.unblocked_by_hub",
                &person.key,
                json!({}),
            )
            .await
            .map_err(|e| e.to_string())?;
        }
    }
    transaction.commit().await.map_err(|e| e.to_string())?;
    Ok(newly_blocked)
}

/// Copies the workspaces of Hub, with who their members are. Does nothing if Hub is
/// unreachable, refuses the secret, or returns an empty list. Returns how many
/// workspaces changed.
pub async fn copy_workspaces(
    pool: &PgPool,
    product: &Product,
    address: &str,
    secret: &SuiteSecret,
) -> Result<usize, String> {
    let caller = Caller::new(address).map_err(|e| e.to_string())?;
    apply_workspaces(pool, product, workspaces_in_hub(caller, secret).await).await
}

async fn workspaces_in_hub(caller: Caller, secret: &SuiteSecret) -> Result<Answer, Failure> {
    caller.get("/v1/suite/workspaces", secret.reveal()).await
}

async fn apply_workspaces(
    pool: &PgPool,
    product: &Product,
    found: Result<Answer, Failure>,
) -> Result<usize, String> {
    let found = found.map_err(|e| e.to_string())?;
    if found.workspaces.is_empty() {
        tracing::warn!("Polder Hub returned no workspaces; keeping what is here");
        return Ok(0);
    }
    workspaces::copy(pool, product.permissions, &found)
        .await
        .map_err(|e| e.to_string())
}

/// Copies the tokens that Hub has for this product, and the workspaces that they need.
/// Does nothing if Hub is unreachable or refuses the secret. Returns how many tokens
/// work here now.
pub async fn copy_tokens(
    pool: &PgPool,
    product: &Product,
    address: &str,
    secret: &SuiteSecret,
) -> Result<usize, String> {
    let caller = Caller::new(address).map_err(|e| e.to_string())?;
    let shared = tokens::ask(&caller, product, secret)
        .await
        .map_err(|e| e.to_string())?;
    tokens::add_organisations(pool, product, &shared)
        .await
        .map_err(|e| format!("{e:?}"))?;
    copy_workspaces(pool, product, address, secret).await?;
    let copied = tokens::apply(pool, product, &shared)
        .await
        .map_err(|e| format!("{e:?}"))?;
    report_use(pool, product, &caller, secret).await;
    Ok(copied)
}

/// Tells Hub when the copies were last used. A failure only goes to the log.
async fn report_use(pool: &PgPool, product: &Product, caller: &Caller, secret: &SuiteSecret) {
    let used = match tokens::used(pool).await {
        Ok(used) => used,
        Err(error) => return tracing::warn!(%error, "Could not read when tokens were used"),
    };
    if used.is_empty() {
        return;
    }
    let path = format!("/v1/suite/tokens/{}/used", product.id());
    if let Err(error) = caller.put(&path, secret.reveal(), &used).await {
        tracing::warn!(%error, "Could not tell Polder Hub when tokens were used");
    }
}

/// The tokens of Hub for this product, with their organisations made here. A failure
/// only goes to the log.
async fn tokens_in_hub(pool: &PgPool, product: &Product, hub: &Hub<'_>) -> Option<SharedTokens> {
    let shared = match hub.caller() {
        Ok(caller) => tokens::ask(&caller, product, hub.secret).await,
        Err(failure) => Err(failure),
    };
    let shared = match shared {
        Ok(shared) => shared,
        Err(error) => {
            tracing::warn!(%error, "Could not ask Polder Hub for the tokens");
            return None;
        }
    };
    match tokens::add_organisations(pool, product, &shared).await {
        Ok(()) => Some(shared),
        Err(error) => {
            tracing::warn!(?error, "Could not copy the tokens of Polder Hub");
            None
        }
    }
}

/// Asks Hub for the workspaces and the tokens once. A failure only goes to the log, and
/// the answer is about the workspaces.
async fn copy_now(pool: &PgPool, sign_in: &SignIn) -> bool {
    let Ok(hub) = Hub::of(sign_in) else {
        return false;
    };
    let product = sign_in.product;
    // First, because a token can be the first thing of its organisation here.
    let shared = tokens_in_hub(pool, product, &hub).await;
    let found = match hub.caller() {
        Ok(caller) => workspaces_in_hub(caller, hub.secret).await,
        Err(failure) => Err(failure),
    };
    let copied = match apply_workspaces(pool, product, found).await {
        Ok(_) => true,
        Err(error) => {
            tracing::warn!(%error, "Could not copy the workspaces of Polder Hub");
            false
        }
    };
    if let Some(shared) = shared {
        match (tokens::apply(pool, product, &shared).await, hub.caller()) {
            (Ok(_), Ok(caller)) => report_use(pool, product, &caller, hub.secret).await,
            (Ok(_), Err(error)) => tracing::warn!(%error, "Could not call Polder Hub"),
            (Err(error), _) => tracing::warn!(?error, "Could not copy the tokens of Polder Hub"),
        }
    }
    copied
}

/// Copies the workspaces now, one copy at a time, and waits only briefly for it. Says
/// whether the copy was done in that time.
async fn refresh(pool: PgPool, sign_in: Arc<SignIn>) -> bool {
    let running = sign_in.refreshing.clone();
    let copy = async move {
        match running.clone().try_lock_owned() {
            Ok(mut done) => {
                // On its own, so that it goes on when nobody waits anymore.
                let task = async move {
                    *done = copy_now(&pool, &sign_in).await;
                    *done
                };
                tokio::spawn(task.in_current_span()).await.unwrap_or(false)
            }
            // Someone else asks Hub already, and their answer is ours.
            Err(_) => *running.lock().await,
        }
    };
    tokio::time::timeout(REFRESH_WAIT, copy)
        .await
        .unwrap_or(false)
}

/// Passes a choice of theme on to Hub, where it is part of the profile. Does nothing in
/// Hub itself.
pub(crate) async fn save_theme(
    sign_in: &SignIn,
    subject: &str,
    theme: Theme,
) -> Result<(), ApiError> {
    if sign_in.product.is_hub() {
        return Ok(());
    }
    let hub = Hub::of(sign_in)?;
    let path = format!("/v1/suite/people/{subject}/theme");
    let choice = theme::Choice { theme };
    let sent = match hub.caller() {
        Ok(caller) => caller.put(&path, hub.secret.reveal(), &choice).await,
        Err(failure) => Err(failure),
    };
    sent.map_err(Failure::into_error)
}

/// For the screens when they open, so that a new workspace shows up straight away, and a
/// theme that was chosen in another product.
async fn post_refresh(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    actor.require_session("Only a person who is signed in can ask Hub for news")?;
    let refreshed = refresh(pool.clone(), sign_in).await;
    let mut answer = json!({ "refreshed": refreshed });
    if let Some(theme) = theme::find(&pool, &actor).await? {
        answer["theme"] = json!(theme);
    }
    Ok(Json(answer))
}

/// Polls Hub in the background, so that blocked people lose access here and workspaces
/// stay the same, without blocking product work.
pub(crate) async fn watch(pool: PgPool, sign_in: Arc<SignIn>) {
    let Ok(hub) = Hub::of(&sign_in) else {
        return;
    };
    tokio::time::sleep(Duration::from_secs(BLOCKED_CHECK_START_SECONDS)).await;
    let mut interval = tokio::time::interval(Duration::from_secs(BLOCKED_CHECK_EVERY_SECONDS));
    loop {
        interval.tick().await;
        let found = match hub.caller() {
            Ok(caller) => people(caller, hub.secret).await,
            Err(failure) => Err(failure),
        };
        if let Err(error) = apply_people(&pool, sign_in.product, found).await {
            tracing::warn!(%error, "Could not check the people in Polder Hub");
        }
        let mut done = sign_in.refreshing.lock().await;
        *done = copy_now(&pool, &sign_in).await;
    }
}
