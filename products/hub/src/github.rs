//! Signing up and signing in with GitHub, over OAuth with PKCE. No scopes: Hub only asks
//! who someone is. The token of GitHub is used for that one question and then forgotten.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, Method, Request, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use openidconnect::{PkceCodeChallenge, PkceCodeVerifier, url::form_urlencoded};
use polder_core::{
    accounts::{self, Permissions, end_sessions},
    audit,
    auth::{self, Actor},
    config::GitHubApp,
    error::ApiError,
    http::Body,
    hub::{Flow, call},
    people,
    sign_in::{self, Account, SignIn},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use crate::{
    blocking,
    login::{First, add_administrator},
};

/// Keeps these flows apart from signing in to a product.
const PURPOSE: &str = "github";
/// The page of Hub that GitHub sends people back to.
const RETURN_PATH: &str = "/github";
const USER_AGENT: &str = "polder-hub";

pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/github/start", post(start))
        .route("/github/finish", post(finish))
}

fn app(sign_in: &SignIn) -> Result<&GitHubApp, ApiError> {
    sign_in.github().ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "github_off",
            "This Hub does not sign in with GitHub",
            "Sign in with a password",
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    /// A path in Hub.
    return_to: Option<String>,
    /// The secret of an invitation link.
    invitation: Option<String>,
}

async fn start(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<Start>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let app = app(&sign_in)?;
    let flow = Flow {
        return_to: Flow::check_page(asked.return_to)?,
        verifier: auth::new_secret()?,
        // Only the hash of the invitation is kept, like with the link itself.
        nonce: asked
            .invitation
            .map(|secret| hex(&auth::hash(&secret)))
            .unwrap_or_default(),
    };
    let state = auth::new_secret()?;
    let challenge =
        PkceCodeChallenge::from_code_verifier_sha256(&PkceCodeVerifier::new(flow.verifier.clone()));
    let redirect_uri = format!("{}{RETURN_PATH}", sign_in.address(&headers)?);
    let query = form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("client_id", app.client_id.as_str()),
            ("redirect_uri", &redirect_uri),
            ("state", &state),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ])
        .finish();
    let url = format!("{}/login/oauth/authorize?{query}", app.site);
    let cookie = flow
        .save(&pool, &sign_in, &headers, PURPOSE, &state)
        .await?;
    let body = Json(json!({ "redirect": url }));
    Ok(([(header::SET_COOKIE, cookie)], body).into_response())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finish {
    state: String,
    code: String,
}

/// The page [`RETURN_PATH`] calls this with what was in its address.
async fn finish(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<Finish>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let app = app(&sign_in)?;
    let flow = match Flow::take(&pool, &sign_in, &headers, PURPOSE, &asked.state).await? {
        Ok(flow) => flow,
        Err(refusal) => return Ok(refusal),
    };
    let redirect_uri = format!("{}{RETURN_PATH}", sign_in.address(&headers)?);
    // Before the database is locked, because GitHub can be slow.
    let who = who_is(app, &redirect_uri, &flow.verifier, &asked.code).await?;
    let invitation = Some(flow.nonce).filter(|hash| !hash.is_empty());
    let (actor, secret, is_new) = sign_in_as(&pool, &sign_in, &who, invitation.as_deref()).await?;
    let mut body = sign_in::session_body(&pool, &sign_in, &actor).await?;
    body["return_to"] = json!(flow.return_to);
    body["is_new"] = json!(is_new);
    let mut response = Json(body).into_response();
    sign_in.add_session_cookies(&mut response, &secret)?;
    Ok(response)
}

/// Someone at GitHub. Only the id says who.
#[derive(Deserialize)]
struct Who {
    id: i64,
    login: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct Token {
    access_token: Option<String>,
}

fn unavailable(cause: &str) -> ApiError {
    tracing::warn!(cause, "Could not use GitHub");
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "github_unavailable",
        "GitHub did not give the expected answer",
        "Try again later. The log of this server says what went wrong.",
    )
}

/// Neither the request nor the answer goes into an error, because they hold the secret
/// and the token.
async fn ask<T: DeserializeOwned>(
    address: &str,
    request: axum::http::request::Builder,
    body: String,
) -> Result<T, ApiError> {
    let request = request
        .header(header::USER_AGENT, USER_AGENT)
        .body(body.into_bytes())
        .map_err(|_| unavailable("the request cannot be made"))?;
    let answer = call(address, request)
        .await
        .map_err(|cause| unavailable(&cause))?;
    if !answer.status().is_success() {
        return Err(unavailable(answer.status().as_str()));
    }
    serde_json::from_slice(answer.body()).map_err(|_| unavailable("the answer cannot be read"))
}

async fn who_is(
    app: &GitHubApp,
    redirect_uri: &str,
    verifier: &str,
    code: &str,
) -> Result<Who, ApiError> {
    let form = form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("client_id", app.client_id.as_str()),
            ("client_secret", app.secret()),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier),
        ])
        .finish();
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("{}/login/oauth/access_token", app.site))
        .header(header::ACCEPT, "application/json")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    let token: Token = ask(&app.site, request, form).await?;
    // GitHub answers 200 with an error when it refuses the code.
    let Some(token) = token.access_token else {
        return Err(ApiError::forbidden(
            "github_refused",
            "GitHub did not accept this sign-in",
            "Start again",
        ));
    };
    let request = Request::builder()
        .method(Method::GET)
        .uri(format!("{}/user", app.api))
        .header(header::ACCEPT, "application/vnd.github+json")
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    let who: Who = ask(&app.api, request, String::new()).await?;
    if who.login.trim().is_empty() {
        return Err(unavailable("there is no login"));
    }
    Ok(who)
}

/// An open invitation to make a new account. A link for a new password is not one.
#[derive(sqlx::FromRow)]
struct Invitation {
    workspace_id: String,
    person_id: String,
    key: String,
}

async fn find_invitation(
    connection: &mut PgConnection,
    hash: &str,
) -> Result<Option<Invitation>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.workspace_id, p.id AS person_id, p.key FROM sign_in_links l
         JOIN people p ON p.id = l.person_id
         WHERE encode(l.hash, 'hex') = $1 AND NOT l.is_reset AND l.expires_at > now()",
    )
    .bind(hash)
    .fetch_optional(connection)
    .await
}

fn not_valid() -> ApiError {
    ApiError::not_found(
        "This link does not work",
        "It may be used, withdrawn or too old. Ask for a new one.",
    )
}

fn no_access() -> ApiError {
    ApiError::forbidden(
        "no_access",
        "You have no access to this Hub",
        "Ask someone who manages accounts here to give you access",
    )
}

/// A new session, and whether the account is new.
async fn sign_in_as(
    pool: &PgPool,
    sign_in: &SignIn,
    who: &Who,
    invitation: Option<&str>,
) -> Result<(Actor, String, bool), ApiError> {
    let mut transaction = pool.begin().await?;
    // Of two sign-ins of one new person, the second waits here and finds them.
    sqlx::query("LOCK TABLE github_accounts IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *transaction)
        .await?;
    let known: Option<(String, String, String)> = sqlx::query_as(
        "SELECT p.id, p.workspace_id, p.key FROM github_accounts g
         JOIN people p ON p.id = g.person_id WHERE g.github_id = $1",
    )
    .bind(who.id)
    .fetch_optional(&mut *transaction)
    .await?;
    let invited = match invitation {
        Some(hash) => find_invitation(&mut transaction, hash).await?,
        None => None,
    };
    let (actor, secret, is_new) = match known {
        Some((person_id, workspace_id, key)) => {
            // So that nobody blocks them in the meantime.
            accounts::lock(&mut transaction, &workspace_id).await?;
            let permissions: Option<Permissions> =
                sqlx::query_scalar("SELECT permissions FROM local_accounts WHERE person_id = $1")
                    .bind(&person_id)
                    .fetch_optional(&mut *transaction)
                    .await?;
            let permissions = match permissions {
                Some(found) if !blocking::is_blocked(&mut transaction, &person_id).await? => found,
                _ => return Err(no_access()),
            };
            if invited.is_some_and(|invited| invited.workspace_id != workspace_id) {
                return Err(ApiError::conflict(
                    "has_workspace",
                    "Your GitHub account already has a workspace on this Hub",
                    "Sign in without the invitation",
                ));
            }
            sqlx::query("UPDATE github_accounts SET login = $2 WHERE github_id = $1")
                .bind(who.id)
                .bind(&who.login)
                .execute(&mut *transaction)
                .await?;
            let account = Account {
                person_id,
                workspace_id,
                permissions,
            };
            let (actor, secret) =
                sign_in::start_session(&mut transaction, sign_in, account, &key).await?;
            (actor, secret, false)
        }
        None => {
            let (actor, secret) = match (invitation, invited) {
                (Some(_), Some(invited)) => join(&mut transaction, sign_in, who, invited).await?,
                // Not a workspace of their own, which they did not ask for.
                (Some(_), None) => return Err(not_valid()),
                (None, _) => new_workspace(&mut transaction, sign_in, who).await?,
            };
            (actor, secret, true)
        }
    };
    transaction.commit().await?;
    Ok((actor, secret, is_new))
}

async fn link(connection: &mut PgConnection, who: &Who, actor: &Actor) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO github_accounts (github_id, person_id, login)
         SELECT $1, id, $2 FROM people WHERE workspace_id = $3 AND key = $4",
    )
    .bind(who.id)
    .bind(&who.login)
    .bind(&actor.workspace_id)
    .bind(&actor.person_key)
    .execute(connection)
    .await?;
    Ok(())
}

/// Uses up the invitation and makes the invited account, without a password.
async fn join(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    who: &Who,
    invited: Invitation,
) -> Result<(Actor, String), ApiError> {
    accounts::lock(connection, &invited.workspace_id).await?;
    // Of two uses at once, only one finds the link to delete.
    let permissions: Option<Permissions> = sqlx::query_scalar(
        "DELETE FROM sign_in_links WHERE person_id = $1 AND NOT is_reset AND expires_at > now()
         RETURNING permissions",
    )
    .bind(&invited.person_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(permissions) = permissions else {
        return Err(not_valid());
    };
    if blocking::is_blocked(connection, &invited.person_id).await? {
        return Err(not_valid());
    }
    let added = sqlx::query(
        "INSERT INTO local_accounts (person_id, permissions) VALUES ($1, $2)
         ON CONFLICT (person_id) DO NOTHING",
    )
    .bind(&invited.person_id)
    .bind(&permissions)
    .execute(&mut *connection)
    .await?;
    if added.rows_affected() == 0 {
        return Err(not_valid());
    }
    end_sessions(connection, &invited.workspace_id, &invited.key, None).await?;
    let account = Account {
        person_id: invited.person_id,
        workspace_id: invited.workspace_id,
        permissions,
    };
    let (actor, secret) =
        sign_in::start_session(connection, sign_in, account, &invited.key).await?;
    link(connection, who, &actor).await?;
    let details = json!({ "github": who.login });
    audit::record(connection, &actor, "account.made", &invited.key, details).await?;
    Ok((actor, secret))
}

/// A new person with a workspace of their own, named after their login.
async fn new_workspace(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    who: &Who,
) -> Result<(Actor, String), ApiError> {
    // Not counted with the sign-ups by password: GitHub already limits who gets this far.
    if !sign_in.is_sign_up_allowed() {
        return Err(ApiError::forbidden(
            "sign_up_closed",
            "Making a new workspace is not possible on this Hub",
            "Ask someone who has an account to invite you",
        ));
    }
    // Of two with one name, the second waits here and gets a number.
    sqlx::query("LOCK TABLE workspaces IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *connection)
        .await?;
    let login: String = who.login.trim().chars().take(90).collect();
    let workspace = free_name(connection, &login).await?;
    let workspace_id = people::ensure_workspace(connection, &workspace).await?;
    let name = who.name.as_deref().map(str::trim).unwrap_or_default();
    let name: String = if name.is_empty() { &login } else { name }
        .chars()
        .take(100)
        .collect();
    let key = key_from(&login);
    let first = First {
        workspace_id,
        workspace: &workspace,
        key: &key,
        name: &name,
        password_hash: None,
    };
    let (actor, secret) = add_administrator(connection, sign_in, first, "signup.done").await?;
    link(connection, who, &actor).await?;
    Ok((actor, secret))
}

async fn free_name(connection: &mut PgConnection, wanted: &str) -> Result<String, ApiError> {
    for number in 1..10_000 {
        let name = match number {
            1 => wanted.to_owned(),
            _ => format!("{wanted} {number}"),
        };
        let is_taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM workspaces WHERE lower(btrim(name)) = lower($1))",
        )
        .bind(&name)
        .fetch_one(&mut *connection)
        .await?;
        if !is_taken {
            return Ok(name);
        }
    }
    Err(ApiError::internal("no free name for a workspace"))
}

/// A valid key for a person, from a GitHub login.
fn key_from(login: &str) -> String {
    let key: String = login
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect();
    if key.is_empty() {
        "user".to_owned()
    } else {
        key
    }
}
