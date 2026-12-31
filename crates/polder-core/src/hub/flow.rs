//! What a browser does at Hub and comes back with: connecting this product, signing in,
//! and showing which account here belongs to whom there.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, Method, header},
    response::{IntoResponse, Response},
    routing::{post, put},
};
use openidconnect::{PkceCodeChallenge, PkceCodeVerifier, url::form_urlencoded};
use serde::Deserialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool, types};

use super::{
    Connection,
    openid::{self, Secrets, Who},
    outgoing::{Caller, Failure, check_address},
    settings,
};
use crate::{
    accounts::{self, Permissions},
    audit,
    auth::{self, Actor},
    error::ApiError,
    http::Body,
    password, people,
    sign_in::{self, Account, Login, RETURN_PATH, SignIn},
};

const FLOW_MINUTES: i32 = 15;
const MOST_FLOWS: i64 = 10_000;
/// Where someone lands who sent no page to go back to.
const START_PAGE: &str = "/";
const SETTINGS_PAGE: &str = "/sign-in-settings";

pub(super) fn routes() -> Router<PgPool> {
    Router::new().route("/hub/link", put(link))
}

/// For someone who is not signed in here yet.
pub(super) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/hub/sign-in", post(start))
        .route("/hub/finish", post(finish))
        .route("/hub/claim-account", post(claim_account))
        .route("/hub/new-account", post(new_account))
        .route("/sign-in-links/hub", post(use_link))
        .route("/setup/hub", post(set_up))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
enum Kind {
    SignIn,
    /// An administrator connects this product.
    Connect,
    /// The same, for a product without accounts.
    SetUp,
    /// Someone who is signed in here shows who they are there.
    Link,
    /// Someone with an invitation, or another link, shows who they are there.
    Invitation,
    /// Signed in there, and not known here yet.
    Unknown,
}

#[derive(sqlx::FromRow)]
struct Flow {
    kind: Kind,
    issuer: String,
    verifier: String,
    nonce: String,
    return_to: String,
    token_id: Option<String>,
    link_hash: Option<Vec<u8>>,
    password_hash: Option<String>,
    who: Option<types::Json<Who>>,
}

impl Flow {
    fn new(kind: Kind, issuer: &str) -> Result<Self, ApiError> {
        Ok(Self {
            kind,
            issuer: issuer.to_owned(),
            verifier: auth::new_secret()?,
            nonce: auth::new_secret()?,
            return_to: START_PAGE.to_owned(),
            token_id: None,
            link_hash: None,
            password_hash: None,
            who: None,
        })
    }

    /// Returns the state for the address, and the cookie for this browser. Another
    /// tab of the same browser keeps working, so an existing cookie stays.
    async fn save(
        &self,
        pool: &PgPool,
        sign_in: &SignIn,
        headers: &HeaderMap,
    ) -> Result<(String, HeaderValue), ApiError> {
        let state = auth::new_secret()?;
        let browser = match sign_in.flow(headers) {
            Some(secret) if auth::is_secret(secret) => secret.to_owned(),
            _ => auth::new_secret()?,
        };
        // Anyone can start one, so there is an end to how many are kept.
        sqlx::query(
            "DELETE FROM sign_in_flows WHERE expires_at < now() OR hash IN
                (SELECT hash FROM sign_in_flows ORDER BY expires_at DESC OFFSET $1)",
        )
        .bind(MOST_FLOWS)
        .execute(pool)
        .await?;
        sqlx::query(
            "INSERT INTO sign_in_flows (hash, browser_hash, kind, issuer, verifier, nonce,
                return_to, token_id, link_hash, password_hash, who, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11,
                now() + make_interval(mins => $12))",
        )
        .bind(auth::hash(&state))
        .bind(auth::hash(&browser))
        .bind(self.kind)
        .bind(&self.issuer)
        .bind(&self.verifier)
        .bind(&self.nonce)
        .bind(&self.return_to)
        .bind(&self.token_id)
        .bind(&self.link_hash)
        .bind(&self.password_hash)
        .bind(&self.who)
        .bind(FLOW_MINUTES)
        .execute(pool)
        .await?;
        Ok((state, sign_in.flow_cookie(&browser, FLOW_MINUTES)?))
    }

    /// Only the browser that started it finds it, and only with the state.
    async fn find(
        connection: &mut PgConnection,
        sign_in: &SignIn,
        headers: &HeaderMap,
        state: &str,
    ) -> Result<Option<Self>, sqlx::Error> {
        let browser = sign_in.flow(headers).unwrap_or_default();
        sqlx::query_as(
            "SELECT kind, issuer, verifier, nonce, return_to, token_id, link_hash,
                password_hash, who
             FROM sign_in_flows
             WHERE hash = $1 AND browser_hash = $2 AND expires_at > now() FOR UPDATE",
        )
        .bind(auth::hash(state))
        .bind(auth::hash(browser))
        .fetch_optional(connection)
        .await
    }

    /// For someone who signed in at Hub and is not known here.
    async fn find_unknown(
        connection: &mut PgConnection,
        sign_in: &SignIn,
        headers: &HeaderMap,
        hub: &Connection,
        state: &str,
    ) -> Result<Option<(Who, String)>, sqlx::Error> {
        let flow = Self::find(connection, sign_in, headers, state).await?;
        Ok(flow
            .filter(|flow| flow.kind == Kind::Unknown && flow.issuer == hub.address)
            .and_then(|flow| Some((flow.who?.0, flow.return_to))))
    }

    async fn delete(connection: &mut PgConnection, state: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM sign_in_flows WHERE hash = $1")
            .bind(auth::hash(state))
            .execute(connection)
            .await?;
        Ok(())
    }
}

/// Only a page of this product, so that signing in never sends someone elsewhere.
/// Browsers read a backslash as a slash, and skip tabs and new lines.
fn check_page(page: Option<String>) -> Result<String, ApiError> {
    let Some(page) = page else {
        return Ok(START_PAGE.to_owned());
    };
    let is_own = page.len() <= 2000
        && page.starts_with('/')
        && !page.starts_with("//")
        && !page.contains(|c: char| c == '\\' || c.is_control());
    if is_own {
        Ok(page)
    } else {
        Err(ApiError::invalid(
            "The page to go back to is not a page of this product",
            "Send a path that starts with one slash, or leave out return_to",
        ))
    }
}

fn flow_over(sign_in: &SignIn) -> Response {
    if let Some(refusal) = sign_in.count_wrong(b"flow") {
        return refusal;
    }
    ApiError::invalid(
        "This took too long, or it started in another browser",
        "Start again",
    )
    .into_response()
}

/// Answers with the address in Hub where the browser must go.
async fn send_there(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    hub: &Connection,
    flow: Flow,
) -> Result<Response, ApiError> {
    let (url, cookie) = sign_in_url(pool, sign_in, headers, hub, flow).await?;
    Ok(redirect(&url, cookie))
}

async fn sign_in_url(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    hub: &Connection,
    flow: Flow,
) -> Result<(String, HeaderValue), ApiError> {
    let redirect_uri = format!("{}{RETURN_PATH}", sign_in.address(headers)?);
    let (state, cookie) = flow.save(pool, sign_in, headers).await?;
    let secrets = Secrets {
        state,
        nonce: &flow.nonce,
        verifier: &flow.verifier,
    };
    let url = openid::sign_in_url(hub, redirect_uri, secrets)
        .await
        .map_err(Failure::into_error)?;
    Ok((url, cookie))
}

fn redirect(url: &str, cookie: HeaderValue) -> Response {
    let body = Json(json!({ "redirect": url }));
    ([(header::SET_COOKIE, cookie)], body).into_response()
}

// Starting.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    /// A path in this product.
    return_to: Option<String>,
}

async fn start(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<Start>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let return_to = check_page(asked.return_to)?;
    let hub = Connection::require(&pool).await?;
    let flow = Flow {
        return_to,
        ..Flow::new(Kind::SignIn, &hub.address)?
    };
    send_there(&pool, &sign_in, &headers, &hub, flow).await
}

/// Someone who is signed in here connects their own account.
async fn link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    actor.require_session("Only a person who is signed in can connect their account")?;
    let hub = Connection::require(&pool).await?;
    let flow = Flow {
        token_id: Some(actor.token_id),
        ..Flow::new(Kind::Link, &hub.address)?
    };
    send_there(&pool, &sign_in, &headers, &hub, flow).await
}

/// The page in Hub where an administrator there approves this product. What comes back
/// is a code, which the servers exchange for the secret of this product.
async fn ask_approval(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    flow: Flow,
) -> Result<Response, ApiError> {
    let address = sign_in.address(headers)?;
    if address == flow.issuer {
        return Err(ApiError::invalid(
            "That is the address of this product itself",
            "Use the address of Polder Hub",
        ));
    }
    // Says at once when there is no Hub, instead of in the middle of it.
    openid::discover(&flow.issuer)
        .await
        .map_err(Failure::into_error)?;
    let (state, cookie) = flow.save(pool, sign_in, headers).await?;
    let verifier = PkceCodeVerifier::new(flow.verifier);
    let challenge = PkceCodeChallenge::from_code_verifier_sha256(&verifier);
    let query = form_urlencoded::Serializer::new(String::new())
        .append_pair("name", sign_in.product.name)
        .append_pair("address", &address)
        .append_pair("state", &state)
        .append_pair("challenge", challenge.as_str())
        .finish();
    let url = format!("{}/connect?{query}", flow.issuer);
    Ok(redirect(&url, cookie))
}

/// For [`settings::connect`], after it checked who asks.
pub(super) async fn connect(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    address: &str,
    token_id: String,
) -> Result<Response, ApiError> {
    let flow = Flow {
        token_id: Some(token_id),
        return_to: SETTINGS_PAGE.to_owned(),
        ..Flow::new(Kind::Connect, address)?
    };
    ask_approval(pool, sign_in, headers, flow).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewSetup {
    code: String,
    address: String,
    /// For an address that is not encrypted.
    #[serde(default)]
    accept_http: bool,
    /// For this product itself, to get in when Hub does not work.
    password: String,
}

/// The first account of this product is the person who approves it in Hub.
async fn set_up(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(new): Body<NewSetup>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    if let Some(refusal) = sign_in::check_setup(&pool, &sign_in, &new.code).await? {
        return Ok(refusal);
    }
    let address = check_address(&new.address, new.accept_http)?;
    password::check_length(&new.password)?;
    let flow = Flow {
        password_hash: Some(password::hash(new.password).await?),
        ..Flow::new(Kind::SetUp, &address)?
    };
    ask_approval(&pool, &sign_in, &headers, flow).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Secret {
    secret: String,
}

/// Someone with an invitation, or with a link for an account that exists.
async fn use_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(Secret { secret }): Body<Secret>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let hash = auth::hash(&secret);
    if accounts::find_link(&pool, &hash).await?.is_none() {
        return accounts::not_valid(&sign_in);
    }
    let hub = Connection::require(&pool).await?;
    let flow = Flow {
        link_hash: Some(hash),
        ..Flow::new(Kind::Invitation, &hub.address)?
    };
    send_there(&pool, &sign_in, &headers, &hub, flow).await
}

// Coming back.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finish {
    state: String,
    code: String,
}

/// The page [`RETURN_PATH`] calls this with what was in its address. The cookies do
/// not come along when a browser arrives from another site, but they do with a call
/// from our own page.
async fn finish(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<Finish>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    // Works once, also when the rest fails.
    let mut transaction = pool.begin().await?;
    let flow = Flow::find(&mut transaction, &sign_in, &headers, &asked.state).await?;
    let Some(flow) = flow.filter(|flow| flow.kind != Kind::Unknown) else {
        return Ok(flow_over(&sign_in));
    };
    Flow::delete(&mut transaction, &asked.state).await?;
    transaction.commit().await?;

    // What a session started, only that same session can finish.
    let actor = match &flow.token_id {
        None => None,
        Some(token_id) => {
            let secret = sign_in.session(&headers).unwrap_or_default();
            let actor = auth::find_session(&pool, sign_in.product, secret).await?;
            if actor.token_id != *token_id {
                return Ok(flow_over(&sign_in));
            }
            Some(actor)
        }
    };
    if matches!(flow.kind, Kind::Connect | Kind::SetUp) {
        return finish_connecting(&pool, &sign_in, &headers, flow, actor, &asked.code).await;
    }
    let hub = Connection::require(&pool).await?;
    // Someone may have connected another one while the browser was away.
    if hub.address != flow.issuer {
        return Ok(flow_over(&sign_in));
    }
    let redirect_uri = format!("{}{RETURN_PATH}", sign_in.address(&headers)?);
    let who = openid::who_is(&hub, redirect_uri, &flow.nonce, &flow.verifier, &asked.code)
        .await
        .map_err(Failure::into_error)?;
    let page = &flow.return_to;
    match (flow.kind, actor, &flow.link_hash) {
        (Kind::Link, Some(actor), _) => {
            link_own(&pool, &sign_in, &actor, &who).await?;
            let body = json!({ "result": "linked", "return_to": page });
            Ok(Json(body).into_response())
        }
        (Kind::Invitation, _, Some(link)) => {
            let Some((actor, secret)) = accept_link(&pool, &sign_in, &who, link).await? else {
                return accounts::not_valid(&sign_in);
            };
            signed_in(&pool, &sign_in, &actor, &secret, page).await
        }
        (Kind::SignIn, ..) => sign_in_as(&pool, &sign_in, &headers, &hub, who, page).await,
        _ => Ok(flow_over(&sign_in)),
    }
}

/// What Hub gives for the code.
#[derive(Deserialize)]
struct Approved {
    client_id: String,
    client_secret: String,
    workspace: String,
    /// The administrator there who approved it.
    person: Approver,
}

#[derive(Deserialize)]
struct Approver {
    subject: String,
    key: String,
    name: String,
}

/// The same browser is signed in here, or has the setup code, and just approved this in
/// Hub. So that is one human, and both accounts are linked.
async fn finish_connecting(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    flow: Flow,
    actor: Option<Actor>,
    code: &str,
) -> Result<Response, ApiError> {
    let caller = Caller::new(&flow.issuer).map_err(Failure::into_error)?;
    let body = json!({
        "code": code,
        "verifier": flow.verifier,
        "address": sign_in.address(headers)?,
    });
    let approved: Approved = caller
        .call(Method::POST, "/v1/connect", None, &body)
        .await
        .map_err(Failure::into_error)?;
    let hub = Connection {
        address: flow.issuer.clone(),
        client_id: approved.client_id,
        client_secret: approved.client_secret,
        everyone_permissions: None,
        is_confirmed: false,
    };
    let who = Who {
        issuer: flow.issuer,
        subject: approved.person.subject,
        name: approved.person.name,
        login: approved.person.key,
    };
    let started = match (actor, flow.password_hash) {
        (Some(actor), _) => {
            let (mut transaction, manager) = accounts::begin(pool, &actor, sign_in.product).await?;
            manager.require_all()?;
            settings::save(&mut transaction, &actor, &hub).await?;
            save_link(&mut transaction, &manager.person_id, &who).await?;
            transaction.commit().await?;
            None
        }
        (None, Some(password_hash)) => {
            let mut transaction = pool.begin().await?;
            let first = sign_in::FirstAccount {
                workspace: &approved.workspace,
                key: &who.login,
                name: &who.name,
                password_hash: &password_hash,
            };
            let (person_id, actor, secret) = first.save(&mut transaction, sign_in).await?;
            settings::save(&mut transaction, &actor, &hub).await?;
            save_link(&mut transaction, &person_id, &who).await?;
            transaction.commit().await?;
            Some(secret)
        }
        (None, None) => return Ok(flow_over(sign_in)),
    };
    // Signing in with it once shows that it works. When it does not, the product stays
    // connected and everybody keeps their password.
    let try_out = Flow {
        return_to: flow.return_to.clone(),
        ..Flow::new(Kind::SignIn, &hub.address)?
    };
    let next = sign_in_url(pool, sign_in, headers, &hub, try_out).await;
    let (url, cookie) = next.map_or((None, None), |(url, cookie)| (Some(url), Some(cookie)));
    let body = json!({ "result": "connected", "return_to": flow.return_to, "redirect": url });
    let mut response = Json(body).into_response();
    if let Some(cookie) = cookie {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    if let Some(secret) = started {
        sign_in.add_session_cookies(&mut response, &secret)?;
    }
    Ok(response)
}

/// Always a new session, so that nobody can prepare one for someone else.
async fn signed_in(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &Actor,
    secret: &str,
    return_to: &str,
) -> Result<Response, ApiError> {
    let session = sign_in::session_body(pool, sign_in, actor).await?;
    let body = json!({ "result": "signed_in", "return_to": return_to, "session": session });
    let mut response = Json(body).into_response();
    sign_in.add_session_cookies(&mut response, secret)?;
    Ok(response)
}

#[derive(sqlx::FromRow)]
struct Known {
    person_id: String,
    workspace_id: String,
    key: String,
    is_removed: bool,
    has_account: bool,
    permissions: Permissions,
}

/// Looks only at who someone is there. A key, name or email that is the same proves
/// nothing, because someone there can choose those.
async fn find_known(
    connection: &mut PgConnection,
    who: &Who,
) -> Result<Option<Known>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id AS person_id, p.workspace_id, p.key, l.removed_at IS NOT NULL AS is_removed,
            a.person_id IS NOT NULL AS has_account, a.permissions
         FROM linked_people l
         JOIN people p ON p.id = l.person_id
         LEFT JOIN local_accounts a ON a.person_id = p.id
         WHERE l.issuer = $1 AND l.subject = $2",
    )
    .bind(&who.issuer)
    .bind(&who.subject)
    .fetch_optional(connection)
    .await
}

/// The caller knows that this is the same human. Refuses someone from there who is
/// another person here already.
async fn save_link(
    connection: &mut PgConnection,
    person_id: &str,
    who: &Who,
) -> Result<(), ApiError> {
    let known = find_known(connection, who).await?;
    if known.is_some_and(|known| known.person_id != person_id) {
        return Err(ApiError::conflict(
            "already_linked",
            format!("{} belongs to another person here", who.name),
            "Sign in to Polder Hub as yourself and try again",
        ));
    }
    sqlx::query(
        "INSERT INTO linked_people (person_id, issuer, subject) VALUES ($1, $2, $3)
         ON CONFLICT (person_id) DO UPDATE
         SET issuer = excluded.issuer, subject = excluded.subject, removed_at = NULL",
    )
    .bind(person_id)
    .bind(&who.issuer)
    .bind(&who.subject)
    .execute(connection)
    .await?;
    Ok(())
}

/// Someone signed in with Hub, so it works. From now on only administrators can still
/// use a password.
async fn confirm(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE hub_connection SET confirmed_at = now() WHERE confirmed_at IS NULL")
        .execute(connection)
        .await?;
    Ok(())
}

fn no_access() -> ApiError {
    ApiError::forbidden(
        "no_access",
        "You have no access to this product",
        "Ask someone who manages accounts here for an invitation",
    )
}

async fn sign_in_as(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    hub: &Connection,
    who: Who,
    return_to: &str,
) -> Result<Response, ApiError> {
    let mut transaction = pool.begin().await?;
    if let Some(known) = find_known(&mut transaction, &who).await? {
        accounts::lock(&mut transaction, &known.workspace_id).await?;
        // Again, now that nobody else can change it.
        let known = find_known(&mut transaction, &who).await?;
        let known = known.filter(|known| known.has_account && !known.is_removed);
        let known = known.ok_or_else(no_access)?;
        let account = Account {
            person_id: known.person_id,
            workspace_id: known.workspace_id,
            permissions: known.permissions,
        };
        let (actor, secret) =
            sign_in::start_session(&mut transaction, sign_in, account, &known.key).await?;
        confirm(&mut transaction).await?;
        transaction.commit().await?;
        return signed_in(pool, sign_in, &actor, &secret, return_to).await;
    }
    transaction.commit().await?;
    // Perhaps they had an account before Hub was connected.
    let can_claim: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM local_accounts a
         WHERE a.password_hash IS NOT NULL AND NOT EXISTS
            (SELECT 1 FROM linked_people l WHERE l.person_id = a.person_id AND l.issuer = $1))",
    )
    .bind(&hub.address)
    .fetch_one(pool)
    .await?;
    let can_join = hub.everyone_permissions.is_some();
    if can_join && !can_claim {
        let (actor, secret) = add_person(pool, sign_in, &who).await?;
        return signed_in(pool, sign_in, &actor, &secret, return_to).await;
    }
    let person = json!({ "name": who.name, "login": who.login });
    let flow = Flow {
        return_to: return_to.to_owned(),
        who: Some(types::Json(who)),
        ..Flow::new(Kind::Unknown, &hub.address)?
    };
    let (state, cookie) = flow.save(pool, sign_in, headers).await?;
    let body = json!({
        "result": "unknown",
        "return_to": return_to,
        "state": state,
        "person": person,
        "with": hub.shown(),
        "can_claim": can_claim,
        "can_join": can_join,
    });
    Ok(([(header::SET_COOKIE, cookie)], Json(body)).into_response())
}

/// Someone new, because an administrator lets in everybody from there. A person here
/// with the same key is someone else.
async fn add_person(
    pool: &PgPool,
    sign_in: &SignIn,
    who: &Who,
) -> Result<(Actor, String), ApiError> {
    let mut transaction = pool.begin().await?;
    let workspace_id: String = sqlx::query_scalar(
        "SELECT p.workspace_id FROM local_accounts a JOIN people p ON p.id = a.person_id
         ORDER BY a.created_at LIMIT 1",
    )
    .fetch_one(&mut *transaction)
    .await?;
    accounts::lock(&mut transaction, &workspace_id).await?;
    let hub = Connection::require(&mut *transaction).await?;
    let permissions = hub
        .everyone_permissions
        .filter(|_| hub.address == who.issuer)
        .ok_or_else(no_access)?;
    if find_known(&mut transaction, who).await?.is_some() {
        return Err(no_access());
    }
    let (person_id, key) =
        people::add_with_free_key(&mut transaction, &workspace_id, &who.login, &who.name).await?;
    sqlx::query("INSERT INTO local_accounts (person_id, permissions) VALUES ($1, $2)")
        .bind(&person_id)
        .bind(&permissions)
        .execute(&mut *transaction)
        .await?;
    save_link(&mut transaction, &person_id, who).await?;
    let details = json!({ "permissions": permissions, "with": who.issuer });
    let account = Account {
        person_id,
        workspace_id,
        permissions: Some(permissions),
    };
    let started = sign_in::start_session(&mut transaction, sign_in, account, &key).await?;
    audit::record(&mut transaction, &started.0, "account.made", &key, details).await?;
    transaction.commit().await?;
    Ok(started)
}

async fn link_own(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &Actor,
    who: &Who,
) -> Result<(), ApiError> {
    let (mut transaction, manager) = accounts::begin(pool, actor, sign_in.product).await?;
    save_link(&mut transaction, &manager.person_id, who).await?;
    confirm(&mut transaction).await?;
    let details = json!({ "with": who.issuer, "as": who.login });
    let person = actor.person()?;
    audit::record(&mut transaction, actor, "account.linked", person, details).await?;
    transaction.commit().await?;
    Ok(())
}

/// Returns nothing when the link was used or withdrawn in the meantime.
async fn accept_link(
    pool: &PgPool,
    sign_in: &SignIn,
    who: &Who,
    hash: &[u8],
) -> Result<Option<(Actor, String)>, ApiError> {
    let Some(link) = accounts::find_link(pool, hash).await? else {
        return Ok(None);
    };
    let mut transaction = pool.begin().await?;
    accounts::lock(&mut transaction, &link.workspace_id).await?;
    let Some((person_id, asked)) = accounts::take_link(&mut transaction, hash).await? else {
        return Ok(None);
    };
    let saved =
        accounts::save_account(&mut transaction, &person_id, link.is_reset, &asked, None).await?;
    let Some(permissions) = saved else {
        return Ok(None);
    };
    save_link(&mut transaction, &person_id, who).await?;
    confirm(&mut transaction).await?;
    accounts::end_sessions(&mut transaction, &link.workspace_id, &link.key, None).await?;
    let account = Account {
        person_id,
        workspace_id: link.workspace_id,
        permissions,
    };
    let started = sign_in::start_session(&mut transaction, sign_in, account, &link.key).await?;
    let action = if link.is_reset {
        "account.linked"
    } else {
        "account.made"
    };
    let details = json!({ "with": who.issuer, "as": who.login });
    audit::record(&mut transaction, &started.0, action, &link.key, details).await?;
    transaction.commit().await?;
    Ok(Some(started))
}

// Someone who signed in there and is not known here.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Claim {
    state: String,
    key: String,
    password: String,
}

/// Shows with the old password which account here is theirs, once.
async fn claim_account(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<Claim>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let hub = Connection::require(&pool).await?;
    let mut connection = pool.acquire().await?;
    let found = Flow::find_unknown(&mut connection, &sign_in, &headers, &hub, &asked.state).await?;
    drop(connection);
    if found.is_none() {
        return Ok(flow_over(&sign_in));
    }
    let login = Login::new(asked.key.trim(), asked.password);
    let checked = match sign_in::check_password(&pool, &sign_in, &headers, login).await? {
        Ok(checked) => checked,
        Err(refusal) => return Ok(refusal),
    };
    let mut transaction = pool.begin().await?;
    accounts::lock(&mut transaction, &checked.account.workspace_id).await?;
    let found =
        Flow::find_unknown(&mut transaction, &sign_in, &headers, &hub, &asked.state).await?;
    let Some((who, return_to)) = found else {
        return Ok(flow_over(&sign_in));
    };
    // Once an account is connected, its old password opens nothing anymore.
    let is_free: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM local_accounts WHERE person_id = $1 AND password_hash = $2)
            AND NOT EXISTS (SELECT 1 FROM linked_people WHERE person_id = $1 AND issuer = $3)",
    )
    .bind(&checked.account.person_id)
    .bind(&checked.password_hash)
    .bind(&who.issuer)
    .fetch_one(&mut *transaction)
    .await?;
    if !is_free {
        return Err(ApiError::conflict(
            "already_linked",
            "That account is connected to someone already",
            "Sign in to Polder Hub as the person it belongs to",
        ));
    }
    Flow::delete(&mut transaction, &asked.state).await?;
    save_link(&mut transaction, &checked.account.person_id, &who).await?;
    let (actor, secret) =
        sign_in::start_session(&mut transaction, &sign_in, checked.account, &checked.key).await?;
    let details = json!({ "with": who.issuer, "as": who.login });
    audit::record(
        &mut transaction,
        &actor,
        "account.linked",
        &checked.key,
        details,
    )
    .await?;
    transaction.commit().await?;
    signed_in(&pool, &sign_in, &actor, &secret, &return_to).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewAccount {
    state: String,
}

/// They had no account here, and everybody from there may have one.
async fn new_account(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<NewAccount>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let hub = Connection::require(&pool).await?;
    let mut transaction = pool.begin().await?;
    let found =
        Flow::find_unknown(&mut transaction, &sign_in, &headers, &hub, &asked.state).await?;
    let Some((who, return_to)) = found else {
        return Ok(flow_over(&sign_in));
    };
    Flow::delete(&mut transaction, &asked.state).await?;
    transaction.commit().await?;
    let (actor, secret) = add_person(&pool, &sign_in, &who).await?;
    signed_in(&pool, &sign_in, &actor, &secret, &return_to).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_back_only_to_a_page_of_this_product() {
        let check = |page: &str| check_page(Some(page.to_owned()));
        for page in ["/", "/projects/PAY?cycle=1", "/a//b"] {
            assert_eq!(check(page).unwrap(), page);
        }
        for page in [
            "",
            "projects",
            "//evil.example",
            "/\\evil.example",
            "/\t/evil.example",
            "https://evil.example",
            "javascript:alert(1)",
        ] {
            assert!(check(page).is_err(), "{page:?}");
        }
        assert_eq!(check_page(None).unwrap(), "/");
    }
}
