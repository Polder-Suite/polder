//! What a browser does at Hub and comes back with: connecting this product and signing in.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use openidconnect::{
    PkceCodeChallenge, PkceCodeVerifier, core::CoreJsonWebKeySet, url::form_urlencoded,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, types};

use super::{
    Connection, HubWorkspace,
    access::{find_known, save_link},
    address, find_workspace,
    openid::{self, Secrets, Who},
    outgoing::{Caller, Failure},
    shown,
};
use crate::{
    accounts::{self, Permissions, more_than_you_have},
    audit,
    auth::{self, Actor},
    error::ApiError,
    http::Body,
    id, people,
    server::Product,
    sign_in::{self, Account, Login, RETURN_PATH, SignIn},
};

const FLOW_MINUTES: i32 = 15;
const MOST_FLOWS: i64 = 10_000;
/// Where someone lands who sent no page to go back to.
const START_PAGE: &str = "/";
const SETTINGS_PAGE: &str = "/sign-in-settings";

pub(super) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/hub/state", get(state))
        .route("/hub/connect", post(connect))
        .route("/hub/sign-in", post(start))
        .route("/hub/finish", post(finish))
        .route("/hub/claim-account", post(claim_account))
        .route("/hub/new-account", post(new_account))
        .route("/sign-in-links/use", post(use_link))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
enum Kind {
    SignIn,
    /// Someone connects this product.
    Connect,
    /// Signed in there, and not known here yet.
    Unknown,
}

#[derive(sqlx::FromRow)]
struct Flow {
    kind: Kind,
    hub_id: Option<String>,
    verifier: String,
    nonce: String,
    return_to: String,
    person_id: Option<String>,
    who: Option<types::Json<Who>>,
}

impl Flow {
    fn new(kind: Kind) -> Result<Self, ApiError> {
        Ok(Self {
            kind,
            hub_id: None,
            verifier: auth::new_secret()?,
            nonce: auth::new_secret()?,
            return_to: START_PAGE.to_owned(),
            person_id: None,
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
            "INSERT INTO sign_in_flows (hash, browser_hash, kind, hub_id, verifier, nonce,
                return_to, person_id, who, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, now() + make_interval(mins => $10))",
        )
        .bind(auth::hash(&state))
        .bind(auth::hash(&browser))
        .bind(self.kind)
        .bind(&self.hub_id)
        .bind(&self.verifier)
        .bind(&self.nonce)
        .bind(&self.return_to)
        .bind(&self.person_id)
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
            "SELECT kind, hub_id, verifier, nonce, return_to, person_id, who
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
            .filter(|flow| flow.kind == Kind::Unknown && flow.hub_id.as_ref() == Some(&hub.hub_id))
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

fn redirect(url: &str, cookie: HeaderValue) -> Response {
    let body = Json(json!({ "redirect": url }));
    ([(header::SET_COOKIE, cookie)], body).into_response()
}

/// What someone who is not signed in sees: whether they can sign in, or connect this
/// product first.
async fn state(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
) -> Result<Json<Value>, ApiError> {
    let state = if super::is_connected(&pool).await? {
        "connected"
    } else if sign_in::setup_needed(&pool).await? {
        "new"
    } else {
        "has_accounts"
    };
    Ok(Json(json!({ "hub": shown(&sign_in)?, "state": state })))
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
        hub_id: Some(hub.hub_id.clone()),
        ..Flow::new(Kind::SignIn)?
    };
    let redirect_uri = format!("{}{RETURN_PATH}", sign_in.address(&headers)?);
    let (state, cookie) = flow.save(&pool, &sign_in, &headers).await?;
    let secrets = Secrets {
        state,
        nonce: &flow.nonce,
        verifier: &flow.verifier,
    };
    let url = openid::sign_in_url(address(&sign_in)?, &hub, redirect_uri, secrets)
        .await
        .map_err(Failure::into_error)?;
    Ok(redirect(&url, cookie))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connect {
    /// Of someone with all permissions, from before Hub. For who has no session.
    key: Option<String>,
    password: Option<String>,
}

/// Who connects this product. Nobody for a new one, because then only the administrator of
/// Hub decides. The inner error is the answer after too many tries.
async fn who_connects(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    asked: Connect,
    is_connected: bool,
) -> Result<Result<Option<String>, Response>, ApiError> {
    if !is_connected && sign_in::setup_needed(pool).await? {
        return Ok(Ok(None));
    }
    if let (Some(key), Some(password), false) = (asked.key, asked.password, is_connected) {
        let login = Login::new(key.trim(), password);
        let checked = match sign_in::check_password(pool, sign_in, headers, login).await? {
            Ok(checked) => checked,
            Err(refusal) => return Ok(Err(refusal)),
        };
        if checked.account.permissions.is_some() {
            return Err(more_than_you_have());
        }
        return Ok(Ok(Some(checked.account.person_id)));
    }
    let secret = sign_in.session(headers).unwrap_or_default();
    let actor = auth::find_session(pool, sign_in.product, secret).await?;
    let (_, manager) = accounts::begin(pool, &actor, sign_in.product).await?;
    manager.require_all()?;
    if let Some(hub) = Connection::find(pool).await?
        && hub.workspace_id != actor.workspace_id
    {
        return Err(not_home_workspace());
    }
    Ok(Ok(Some(manager.person_id)))
}

fn not_home_workspace() -> ApiError {
    ApiError::forbidden(
        "not_home_workspace",
        "Only an administrator of the workspace that connected this product can do this",
        "Ask an administrator of that workspace",
    )
}

/// Sends the browser to the page in Hub where an administrator there approves this product.
/// What comes back is a code, which the servers exchange for the secret of this product.
async fn connect(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<Connect>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let is_connected = super::is_connected(&pool).await?;
    let person_id = match who_connects(&pool, &sign_in, &headers, asked, is_connected).await? {
        Ok(person_id) => person_id,
        Err(refusal) => return Ok(refusal),
    };
    let hub_address = address(&sign_in)?;
    let own_address = sign_in.address(&headers)?;
    // Says at once when there is no Hub, instead of in the middle of it.
    openid::discover(hub_address, None)
        .await
        .map_err(Failure::into_error)?;
    let page = if is_connected {
        SETTINGS_PAGE
    } else {
        START_PAGE
    };
    let flow = Flow {
        person_id,
        return_to: page.to_owned(),
        ..Flow::new(Kind::Connect)?
    };
    let (state, cookie) = flow.save(&pool, &sign_in, &headers).await?;
    let verifier = PkceCodeVerifier::new(flow.verifier);
    let challenge = PkceCodeChallenge::from_code_verifier_sha256(&verifier);
    let query = form_urlencoded::Serializer::new(String::new())
        .append_pair("name", sign_in.product.name)
        .append_pair("address", &own_address)
        .append_pair("state", &state)
        .append_pair("challenge", challenge.as_str())
        .finish();
    let url = format!("{hub_address}/connect?{query}");
    Ok(redirect(&url, cookie))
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

    if flow.kind == Kind::Connect {
        return finish_connecting(&pool, &sign_in, &headers, flow, &asked.code).await;
    }
    let hub = Connection::require(&pool).await?;
    // Someone may have connected another one while the browser was away.
    if flow.hub_id.as_ref() != Some(&hub.hub_id) {
        return Ok(flow_over(&sign_in));
    }
    let redirect_uri = format!("{}{RETURN_PATH}", sign_in.address(&headers)?);
    let hub_address = address(&sign_in)?;
    let (nonce, verifier) = (&flow.nonce, &flow.verifier);
    let who = openid::who_is(
        hub_address,
        &hub,
        redirect_uri,
        nonce,
        verifier,
        &asked.code,
    )
    .await
    .map_err(Failure::into_error)?;
    sign_in_as(&pool, &sign_in, &headers, &hub, who, &flow.return_to).await
}

/// What Hub gives for the code.
#[derive(Deserialize)]
struct Approved {
    hub_id: String,
    keys: CoreJsonWebKeySet,
    client_id: String,
    client_secret: String,
    workspace: String,
    /// The home workspace of that Hub.
    workspace_id: String,
    /// The administrator there who approved it.
    person: Approver,
}

#[derive(Deserialize)]
struct Approver {
    subject: String,
    key: String,
    name: String,
}

/// The same browser started this, with all permissions here or in a product without anybody,
/// and just approved it in Hub. So that is one human.
async fn finish_connecting(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    flow: Flow,
    code: &str,
) -> Result<Response, ApiError> {
    let hub_address = address(sign_in)?;
    let caller = Caller::new(hub_address).map_err(Failure::into_error)?;
    let body = json!({
        "code": code,
        "verifier": flow.verifier,
        "address": sign_in.address(headers)?,
    });
    let approved: Approved = caller
        .call(Method::POST, "/v1/connect", None, &body)
        .await
        .map_err(Failure::into_error)?;
    let who = Who {
        subject: approved.person.subject,
        name: approved.person.name,
        login: approved.person.key,
        workspace_id: approved.workspace_id,
        workspace: approved.workspace,
        admin: true,
    };
    let mut transaction = pool.begin().await?;
    let found = match &flow.person_id {
        Some(person_id) => find_administrator(&mut transaction, person_id).await?,
        None => make_administrator(&mut transaction, &who.workspace, &who).await?,
    };
    let Some((account, key)) = found else {
        return Ok(flow_over(sign_in));
    };
    // It may have been connected to another workspace while the browser was away.
    let home: Option<String> = sqlx::query_scalar("SELECT workspace_id FROM hub_connection")
        .fetch_optional(&mut *transaction)
        .await?;
    if home.is_some_and(|home| home != account.workspace_id) {
        return Ok(flow_over(sign_in));
    }
    sqlx::query(
        "INSERT INTO hub_connection (hub_id, keys, client_id, client_secret, workspace_id)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (only_one) DO UPDATE
         SET hub_id = excluded.hub_id, keys = excluded.keys, client_id = excluded.client_id,
             client_secret = excluded.client_secret, workspace_id = excluded.workspace_id,
             connected_at = now()",
    )
    .bind(&approved.hub_id)
    .bind(types::Json(&approved.keys))
    .bind(&approved.client_id)
    .bind(&approved.client_secret)
    .bind(&account.workspace_id)
    .execute(&mut *transaction)
    .await?;
    // People of another Hub do not get in by themselves, so what was set for it is gone.
    sqlx::query(
        "DELETE FROM hub_workspaces
         WHERE workspace_id = $1 AND (hub_id <> $2 OR hub_workspace_id <> $3)",
    )
    .bind(&account.workspace_id)
    .bind(&approved.hub_id)
    .bind(&who.workspace_id)
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "INSERT INTO hub_workspaces (hub_id, hub_workspace_id, workspace_id) VALUES ($1, $2, $3)
         ON CONFLICT (hub_id, hub_workspace_id) DO UPDATE
         SET workspace_id = excluded.workspace_id",
    )
    .bind(&approved.hub_id)
    .bind(&who.workspace_id)
    .bind(&account.workspace_id)
    .execute(&mut *transaction)
    .await?;
    let is_linked: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM linked_people WHERE person_id = $1 AND hub_id = $2)",
    )
    .bind(&account.person_id)
    .bind(&approved.hub_id)
    .fetch_one(&mut *transaction)
    .await?;
    if !is_linked {
        save_link(&mut transaction, &approved.hub_id, &account.person_id, &who).await?;
    }
    let (actor, secret) = sign_in::start_session(&mut transaction, sign_in, account, &key).await?;
    let details = json!({ "as": who.login });
    audit::record(
        &mut transaction,
        &actor,
        "hub.connected",
        hub_address,
        details,
    )
    .await?;
    transaction.commit().await?;
    signed_in(pool, sign_in, &actor, &secret, "connected", &flow.return_to).await
}

/// Someone who could connect this product when they started, and still can.
async fn find_administrator(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<Option<(Account, String)>, sqlx::Error> {
    let workspace_id: String = sqlx::query_scalar("SELECT workspace_id FROM people WHERE id = $1")
        .bind(person_id)
        .fetch_one(&mut *connection)
        .await?;
    accounts::lock(connection, &workspace_id).await?;
    let key: Option<String> = sqlx::query_scalar(
        "SELECT p.key FROM people p JOIN local_accounts a ON a.person_id = p.id
         WHERE p.id = $1 AND a.permissions IS NULL",
    )
    .bind(person_id)
    .fetch_optional(connection)
    .await?;
    let account = Account {
        person_id: person_id.to_owned(),
        workspace_id,
        permissions: None,
    };
    Ok(key.map(|key| (account, key)))
}

/// The first person of a new product, with all permissions. Nothing when someone else was
/// first.
async fn make_administrator(
    connection: &mut PgConnection,
    workspace: &str,
    who: &Who,
) -> Result<Option<(Account, String)>, ApiError> {
    // Of two people who do this at once, the second waits here.
    sqlx::query("LOCK TABLE hub_connection IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *connection)
        .await?;
    let is_new: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT 1 FROM hub_connection)
            AND NOT EXISTS (SELECT 1 FROM local_accounts)",
    )
    .fetch_one(&mut *connection)
    .await?;
    if !is_new {
        return Ok(None);
    }
    // The command `token` can have made one already.
    let mut found: Vec<String> = sqlx::query_scalar("SELECT id FROM workspaces LIMIT 2")
        .fetch_all(&mut *connection)
        .await?;
    let workspace_id = match found.pop().filter(|_| found.is_empty()) {
        Some(only) => only,
        None => people::ensure_workspace(connection, workspace.trim()).await?,
    };
    let (person_id, key) = add_account(connection, &workspace_id, who, &None).await?;
    let account = Account {
        person_id,
        workspace_id,
        permissions: None,
    };
    Ok(Some((account, key)))
}

/// Someone new here, who may be somebody else than a person with the same key.
async fn add_account(
    connection: &mut PgConnection,
    workspace_id: &str,
    who: &Who,
    permissions: &Permissions,
) -> Result<(String, String), ApiError> {
    let (person_id, key) =
        people::add_with_free_key(connection, workspace_id, &who.login, &who.name).await?;
    sqlx::query("INSERT INTO local_accounts (person_id, permissions) VALUES ($1, $2)")
        .bind(&person_id)
        .bind(permissions)
        .execute(connection)
        .await?;
    Ok((person_id, key))
}

/// Always a new session, so that nobody can prepare one for someone else.
async fn signed_in(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &Actor,
    secret: &str,
    result: &str,
    return_to: &str,
) -> Result<Response, ApiError> {
    let session = sign_in::session_body(pool, sign_in, actor).await?;
    let body = json!({ "result": result, "return_to": return_to, "session": session });
    let mut response = Json(body).into_response();
    sign_in.add_session_cookies(&mut response, secret)?;
    Ok(response)
}

fn no_access() -> ApiError {
    ApiError::forbidden(
        "no_access",
        "You have no access to this product",
        "Ask someone who manages accounts here to give you access",
    )
}

/// The workspace here for the one in Hub, made at the first sign-in from it. A workspace
/// with the same name is never taken over, because anybody can choose a name in Hub.
async fn local_workspace(
    pool: &PgPool,
    product: &Product,
    hub: &Connection,
    who: &Who,
) -> Result<String, ApiError> {
    if let Some(found) = find_workspace(pool, &hub.hub_id, &who.workspace_id).await? {
        return Ok(found.workspace_id);
    }
    let mut transaction = pool.begin().await?;
    // Of two people who do this at once, the second waits here and finds it.
    sqlx::query("LOCK TABLE hub_workspaces IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *transaction)
        .await?;
    if let Some(found) = find_workspace(&mut *transaction, &hub.hub_id, &who.workspace_id).await? {
        return Ok(found.workspace_id);
    }
    let workspace_id = add_workspace(&mut transaction, who.workspace.trim()).await?;
    // Everything but who gets in and who is here.
    let everyone: Vec<&str> = product
        .permissions
        .iter()
        .copied()
        .filter(|permission| ![accounts::MANAGE, "people:write"].contains(permission))
        .collect();
    sqlx::query(
        "INSERT INTO hub_workspaces (hub_id, hub_workspace_id, workspace_id, everyone_permissions)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(&hub.hub_id)
    .bind(&who.workspace_id)
    .bind(&workspace_id)
    .bind((!everyone.is_empty()).then_some(everyone))
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(workspace_id)
}

/// A new one, with a number after the name when the name is taken.
async fn add_workspace(connection: &mut PgConnection, name: &str) -> Result<String, ApiError> {
    let workspace_id = id::new("wsp");
    for number in 1..10_000 {
        let name = match number {
            1 => name.to_owned(),
            _ => format!("{name} {number}"),
        };
        let added = sqlx::query(
            "INSERT INTO workspaces (id, name) VALUES ($1, $2) ON CONFLICT (name) DO NOTHING",
        )
        .bind(&workspace_id)
        .bind(&name)
        .execute(&mut *connection)
        .await?;
        if added.rows_affected() == 1 {
            return Ok(workspace_id);
        }
    }
    Err(ApiError::internal("no free name for a workspace"))
}

async fn sign_in_as(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    hub: &Connection,
    who: Who,
    return_to: &str,
) -> Result<Response, ApiError> {
    let workspace_id = local_workspace(pool, sign_in.product, hub, &who).await?;
    let mut transaction = pool.begin().await?;
    accounts::lock(&mut transaction, &workspace_id).await?;
    if let Some(known) = find_known(&mut transaction, &hub.hub_id, &who.subject).await? {
        let known = Some(known).filter(|known| {
            known.has_account && !known.is_blocked && known.workspace_id == workspace_id
        });
        let known = known.ok_or_else(no_access)?;
        let account = Account {
            person_id: known.person_id,
            workspace_id,
            permissions: known.permissions,
        };
        let (actor, secret) =
            sign_in::start_session(&mut transaction, sign_in, account, &known.key).await?;
        transaction.commit().await?;
        return signed_in(pool, sign_in, &actor, &secret, "signed_in", return_to).await;
    }
    transaction.commit().await?;
    let is_home = workspace_id == hub.workspace_id;
    // Perhaps they had an account before Hub was connected, which only the home workspace can.
    let can_claim: bool = is_home
        && sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM local_accounts a JOIN people p ON p.id = a.person_id
             WHERE p.workspace_id = $1 AND a.password_hash IS NOT NULL)",
        )
        .bind(&workspace_id)
        .fetch_one(pool)
        .await?;
    let found = find_workspace(pool, &hub.hub_id, &who.workspace_id).await?;
    let can_join = found.is_some_and(|found| permissions_of_new(hub, &found, &who).is_some());
    if can_join && !can_claim {
        let (actor, secret) = add_person(pool, sign_in, &hub.hub_id, &who).await?;
        return signed_in(pool, sign_in, &actor, &secret, "signed_in", return_to).await;
    }
    let person = json!({ "name": who.name, "login": who.login });
    let flow = Flow {
        return_to: return_to.to_owned(),
        who: Some(types::Json(who)),
        hub_id: Some(hub.hub_id.clone()),
        ..Flow::new(Kind::Unknown)?
    };
    let (state, cookie) = flow.save(pool, sign_in, headers).await?;
    let body = json!({
        "result": "unknown",
        "return_to": return_to,
        "state": state,
        "person": person,
        "hub": shown(sign_in)?,
        "can_claim": can_claim,
        "can_join": can_join,
    });
    Ok(([(header::SET_COOKIE, cookie)], Json(body)).into_response())
}

/// What someone who is not known here gets, or nothing when they do not get in by
/// themselves. An administrator of another workspace than the home one has all permissions,
/// because nobody else here could give them any.
fn permissions_of_new(hub: &Connection, found: &HubWorkspace, who: &Who) -> Option<Permissions> {
    if who.admin && found.workspace_id != hub.workspace_id {
        Some(None)
    } else {
        found.everyone_permissions.clone().map(Some)
    }
}

/// Someone new, because everybody of their workspace gets in, or they run it. A person here
/// with the same key is someone else.
async fn add_person(
    pool: &PgPool,
    sign_in: &SignIn,
    hub_id: &str,
    who: &Who,
) -> Result<(Actor, String), ApiError> {
    let mut transaction = pool.begin().await?;
    let found = find_workspace(&mut *transaction, hub_id, &who.workspace_id).await?;
    let workspace_id = found.ok_or_else(no_access)?.workspace_id;
    accounts::lock(&mut transaction, &workspace_id).await?;
    // Now that nobody else can change it.
    let hub = Connection::require(&mut *transaction).await?;
    let found = find_workspace(&mut *transaction, hub_id, &who.workspace_id).await?;
    let permissions = found
        .filter(|_| hub.hub_id == hub_id)
        .and_then(|found| permissions_of_new(&hub, &found, who));
    let is_known = find_known(&mut transaction, &hub.hub_id, &who.subject).await?;
    let Some(permissions) = permissions.filter(|_| is_known.is_none()) else {
        return Err(no_access());
    };
    let (person_id, key) = add_account(&mut transaction, &workspace_id, who, &permissions).await?;
    save_link(&mut transaction, &hub.hub_id, &person_id, who).await?;
    let details = json!({ "permissions": accounts::to_names(&permissions), "as": who.login });
    let account = Account {
        person_id,
        workspace_id,
        permissions,
    };
    let started = sign_in::start_session(&mut transaction, sign_in, account, &key).await?;
    audit::record(&mut transaction, &started.0, "account.made", &key, details).await?;
    transaction.commit().await?;
    Ok(started)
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
    // Old passwords are from before Hub, so only the home workspace has accounts to claim.
    if checked.account.workspace_id != hub.workspace_id {
        return Err(sign_in::wrong_login());
    }
    let mut transaction = pool.begin().await?;
    accounts::lock(&mut transaction, &checked.account.workspace_id).await?;
    let found =
        Flow::find_unknown(&mut transaction, &sign_in, &headers, &hub, &asked.state).await?;
    let Some((who, return_to)) = found else {
        return Ok(flow_over(&sign_in));
    };
    let workspace = find_workspace(&mut *transaction, &hub.hub_id, &who.workspace_id).await?;
    if workspace.is_none_or(|found| found.workspace_id != hub.workspace_id) {
        return Err(no_access());
    }
    // Once an account is connected, its old password opens nothing anymore.
    let is_free: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM local_accounts WHERE person_id = $1 AND password_hash = $2)
            AND NOT EXISTS (SELECT 1 FROM linked_people WHERE person_id = $1 AND hub_id = $3)",
    )
    .bind(&checked.account.person_id)
    .bind(&checked.password_hash)
    .bind(&hub.hub_id)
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
    save_link(
        &mut transaction,
        &hub.hub_id,
        &checked.account.person_id,
        &who,
    )
    .await?;
    let (actor, secret) =
        sign_in::start_session(&mut transaction, &sign_in, checked.account, &checked.key).await?;
    let details = json!({ "as": who.login });
    audit::record(
        &mut transaction,
        &actor,
        "account.linked",
        &checked.key,
        details,
    )
    .await?;
    transaction.commit().await?;
    signed_in(&pool, &sign_in, &actor, &secret, "signed_in", &return_to).await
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
    let (actor, secret) = add_person(&pool, &sign_in, &hub.hub_id, &who).await?;
    signed_in(&pool, &sign_in, &actor, &secret, "signed_in", &return_to).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UseLink {
    secret: String,
}

/// The link that the command `sign-in` printed, for when Hub is lost.
async fn use_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<UseLink>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let mut transaction = pool.begin().await?;
    // Of two uses at once, only one finds it.
    let person_id: Option<String> = sqlx::query_scalar(
        "DELETE FROM sign_in_links WHERE hash = $1 AND expires_at > now() RETURNING person_id",
    )
    .bind(auth::hash(&asked.secret))
    .fetch_optional(&mut *transaction)
    .await?;
    let found = match person_id {
        Some(person_id) => find_administrator(&mut transaction, &person_id).await?,
        None => None,
    };
    let Some((account, key)) = found else {
        // One answer for every link that does not work, so that it tells nothing.
        return sign_in.count_wrong(b"link").map_or_else(
            || {
                Err(ApiError::not_found(
                    "This link does not work",
                    "It may be used or too old. Make a new one with the command sign-in.",
                ))
            },
            Ok,
        );
    };
    let (actor, secret) = sign_in::start_session(&mut transaction, &sign_in, account, &key).await?;
    audit::record(
        &mut transaction,
        &actor,
        "sign_in_link.used",
        &key,
        json!({}),
    )
    .await?;
    transaction.commit().await?;
    sign_in::signed_in(&pool, &sign_in, StatusCode::OK, &actor, &secret).await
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
