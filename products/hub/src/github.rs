//! Signing up and signing in with GitHub, over OAuth with PKCE. No scopes: Hub only asks
//! who someone is. The token of GitHub is used for that one question and then forgotten.
//!
//! This is the only way into Hub, also for the first account and for an invitation.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, Method, Request, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use openidconnect::{PkceCodeChallenge, PkceCodeVerifier, url::form_urlencoded};
use polder_core::{
    accounts::{self, Permissions, end_sessions},
    audit,
    auth::{self, Actor},
    config::GitHubApp,
    error::ApiError,
    http::{Body, check_name},
    hub::{Flow, call},
    people,
    sign_in::{self, Account, SignIn},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{
    blocking, organisations,
    terms::{self, Terms},
};

/// Keeps these flows apart from signing in to a product.
const PURPOSE: &str = "github";
/// Someone new who came back from GitHub and has not named their organisation yet.
const NAMING: &str = "organisation";
/// The page of Hub that GitHub sends people back to.
const RETURN_PATH: &str = "/github";
const USER_AGENT: &str = "polder-hub";

/// Signing in needs no token.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/setup", get(get_setup))
        .route("/github/start", post(start))
        .route("/github/finish", post(finish))
        .route("/github/organisation", post(make_organisation))
}

async fn get_setup(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
) -> Result<Json<Value>, ApiError> {
    let needed = sign_in.setup_needed(&pool).await?;
    let sign_up = sign_in.is_sign_up_allowed();
    let github = sign_in.github().is_some();
    Ok(Json(
        json!({ "needed": needed, "sign_up": sign_up, "github": github }),
    ))
}

/// The server does not start without it.
fn app(sign_in: &SignIn) -> Result<&GitHubApp, ApiError> {
    sign_in
        .github()
        .ok_or_else(|| ApiError::internal("GitHub is not set up"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    /// A path in Hub.
    return_to: Option<String>,
    /// The secret of an invitation link.
    invitation: Option<String>,
    /// For the first account on this server.
    setup: Option<Setup>,
    /// With an invitation, on an installation that has terms.
    #[serde(default)]
    accept_terms: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    /// From the log of the server.
    code: String,
    /// The name of the first organisation.
    organisation: String,
}

/// What a flow is for, kept with it on the server while the browser is at GitHub.
enum Wanted<'a> {
    SignIn,
    /// The hash of the secret, because the secret is not kept, like with the link itself,
    /// and whether the terms were accepted.
    Invitation(&'a str, bool),
    /// The first account, with the name of its organisation. The setup code was right.
    Setup(&'a str),
}

impl<'a> Wanted<'a> {
    fn read(stored: &'a str) -> Self {
        match stored.split_once(':') {
            Some(("invitation", hash)) => Self::Invitation(hash, false),
            Some(("accepted", hash)) => Self::Invitation(hash, true),
            Some(("setup", organisation)) => Self::Setup(organisation),
            _ => Self::SignIn,
        }
    }
}

async fn start(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    Extension(terms): Extension<Arc<Option<Terms>>>,
    headers: HeaderMap,
    Body(asked): Body<Start>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let app = app(&sign_in)?;
    let wanted = match (asked.setup, asked.invitation) {
        (None, None) => String::new(),
        (None, Some(secret)) => {
            let what = match (terms.is_some(), asked.accept_terms) {
                (false, _) => "invitation",
                (true, true) => "accepted",
                (true, false) => return Err(terms::not_accepted()),
            };
            format!("{what}:{}", hex(&auth::hash(&secret)))
        }
        (Some(setup), None) => {
            if !sign_in.setup_needed(&pool).await? {
                return Err(already_set_up());
            }
            // The right code always works, so nobody can block setup with wrong ones.
            let is_right = sign_in.is_setup_code(&setup.code);
            if !is_right.ok_or_else(ApiError::not_ready)? {
                return match sign_in.count_wrong(b"setup") {
                    Some(refusal) => Ok(refusal),
                    None => Err(ApiError::forbidden(
                        "wrong_code",
                        "The setup code is not right",
                        "Copy the code from the log of the server. Every start makes a new one.",
                    )),
                };
            }
            format!("setup:{}", check_name("organisation", &setup.organisation)?)
        }
        (Some(_), Some(_)) => {
            return Err(ApiError::invalid(
                "Setup and an invitation do not go together",
                "Send only one of them",
            ));
        }
    };
    let flow = Flow {
        return_to: Flow::check_page(asked.return_to)?,
        verifier: auth::new_secret()?,
        nonce: wanted,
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
    Extension(terms): Extension<Arc<Option<Terms>>>,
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
    let wanted = Wanted::read(&flow.nonce);
    match sign_in_as(&pool, &sign_in, terms.as_ref().as_ref(), &who, wanted).await? {
        SignedIn::As {
            actor,
            secret,
            is_new,
        } => {
            let page = flow.return_to;
            signed_in(&pool, &sign_in, &headers, page, actor, &secret, is_new).await
        }
        SignedIn::Nobody { suggested_name } => {
            let body = json!({ "suggested_name": suggested_name, "terms": *terms });
            ask_for_organisation(&pool, &sign_in, &headers, who, flow.return_to, body).await
        }
    }
}

/// The answer with a new session.
async fn signed_in(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    return_to: String,
    actor: Actor,
    secret: &str,
    is_new: bool,
) -> Result<Response, ApiError> {
    // Only now, so that a sign-in that is refused leaves the session alone.
    sign_in
        .end_session(&mut *pool.acquire().await?, headers)
        .await?;
    let mut body = sign_in::session_body(pool, sign_in, &actor).await?;
    body["return_to"] = json!(return_to);
    body["is_new"] = json!(is_new);
    let mut response = Json(body).into_response();
    sign_in.add_session_cookie(&mut response, secret)?;
    Ok(response)
}

/// Keeps who GitHub said this is, for this browser and for a short while, until the
/// organisation has a name. Nothing else is made before that.
async fn ask_for_organisation(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    who: Who,
    return_to: String,
    mut needed: Value,
) -> Result<Response, ApiError> {
    let flow = Flow {
        return_to,
        verifier: String::new(),
        nonce: serde_json::to_string(&who).map_err(|_| unavailable("the answer cannot be kept"))?,
    };
    let state = auth::new_secret()?;
    let cookie = flow.save(pool, sign_in, headers, NAMING, &state).await?;
    needed["state"] = json!(state);
    let body = Json(json!({ "organisation_needed": needed }));
    Ok(([(header::SET_COOKIE, cookie)], body).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MakeOrganisation {
    /// From the answer of `finish`.
    state: String,
    organisation: String,
    /// On an installation that has terms.
    #[serde(default)]
    accept_terms: bool,
}

/// Makes the organisation of someone new, with the name they chose, and signs them in.
async fn make_organisation(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    Extension(terms): Extension<Arc<Option<Terms>>>,
    headers: HeaderMap,
    Body(asked): Body<MakeOrganisation>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    if terms.is_some() && !asked.accept_terms {
        return Err(terms::not_accepted());
    }
    // Before the flow is used up, so that a wrong name can be corrected.
    let name = &check_name("organisation", &asked.organisation)?;
    let flow = match Flow::take(&pool, &sign_in, &headers, NAMING, &asked.state).await? {
        Ok(flow) => flow,
        Err(refusal) => return Ok(refusal),
    };
    let who: Who =
        serde_json::from_str(&flow.nonce).map_err(|_| ApiError::internal("cannot read a flow"))?;
    let mut transaction = pool.begin().await?;
    organisations::lock_accounts(&mut transaction).await?;
    // They can have got an account in the meantime, such as in another tab.
    let (actor, secret, is_new) = match organisations::last_used(&mut transaction, who.id).await? {
        Some(person_id) => {
            let (actor, secret) =
                organisations::enter(&mut transaction, &sign_in, &person_id).await?;
            (actor, secret, false)
        }
        None => match new_organisation(&mut transaction, &sign_in, &who, name).await {
            Ok((actor, secret)) => {
                if let (Some(terms), Some(key)) = (terms.as_ref(), &actor.person_key) {
                    terms::record(&mut transaction, terms, &actor.organisation_id, key).await?;
                }
                (actor, secret, true)
            }
            Err(error) if error.code == "name_taken" => {
                // Kept again, to try another name.
                flow.save(&pool, &sign_in, &headers, NAMING, &asked.state)
                    .await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        },
    };
    transaction.commit().await?;
    let page = flow.return_to;
    signed_in(&pool, &sign_in, &headers, page, actor, &secret, is_new).await
}

/// Someone at GitHub. Only the id says who.
#[derive(Deserialize, Serialize)]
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

/// An open invitation.
#[derive(sqlx::FromRow)]
struct Invitation {
    organisation_id: String,
    person_id: String,
    key: String,
}

async fn find_invitation(
    connection: &mut PgConnection,
    hash: &str,
) -> Result<Option<Invitation>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.organisation_id, p.id AS person_id, p.key FROM sign_in_links l
         JOIN people p ON p.id = l.person_id
         WHERE encode(l.hash, 'hex') = $1 AND l.expires_at > now()",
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

fn already_set_up() -> ApiError {
    ApiError::conflict(
        "already_set_up",
        "There is nothing to set up",
        "Sign in, or sign up when this Hub allows that",
    )
}

enum SignedIn {
    /// A new session, and whether the account is new.
    As {
        actor: Actor,
        secret: String,
        is_new: bool,
    },
    /// Someone without an account, who may make an organisation.
    Nobody { suggested_name: String },
}

async fn sign_in_as(
    pool: &PgPool,
    sign_in: &SignIn,
    terms: Option<&Terms>,
    who: &Who,
    wanted: Wanted<'_>,
) -> Result<SignedIn, ApiError> {
    let mut transaction = pool.begin().await?;
    // Of two sign-ins of one new person, the second waits here and finds them.
    organisations::lock_accounts(&mut transaction).await?;
    sqlx::query("UPDATE github_accounts SET login = $2 WHERE github_id = $1")
        .bind(who.id)
        .bind(&who.login)
        .execute(&mut *transaction)
        .await?;
    let (actor, secret, is_new) = match wanted {
        Wanted::Setup(organisation) => {
            let (actor, secret) = set_up(&mut transaction, sign_in, who, organisation).await?;
            (actor, secret, true)
        }
        Wanted::Invitation(hash, accepted) => {
            let invited = find_invitation(&mut transaction, hash)
                .await?
                .ok_or_else(not_valid)?;
            // Someone who is in this organisation already gets no second account there, also
            // not when they are blocked. The invitation then stays.
            let here: Option<String> = sqlx::query_scalar(
                "SELECT p.id FROM github_accounts g JOIN people p ON p.id = g.person_id
                 WHERE g.github_id = $1 AND p.organisation_id = $2",
            )
            .bind(who.id)
            .bind(&invited.organisation_id)
            .fetch_optional(&mut *transaction)
            .await?;
            match here {
                Some(person_id) => {
                    let (actor, secret) =
                        organisations::enter(&mut transaction, sign_in, &person_id).await?;
                    (actor, secret, false)
                }
                None => {
                    if terms.is_some() && !accepted {
                        return Err(terms::not_accepted());
                    }
                    let (organisation_id, key) =
                        (invited.organisation_id.clone(), invited.key.clone());
                    let (actor, secret) =
                        join(&mut transaction, sign_in, who, invited, hash).await?;
                    if let Some(terms) = terms {
                        terms::record(&mut transaction, terms, &organisation_id, &key).await?;
                    }
                    (actor, secret, true)
                }
            }
        }
        Wanted::SignIn => match organisations::last_used(&mut transaction, who.id).await? {
            Some(person_id) => {
                let (actor, secret) =
                    organisations::enter(&mut transaction, sign_in, &person_id).await?;
                (actor, secret, false)
            }
            None => {
                check_sign_up(sign_in)?;
                let suggested_name = free_name(&mut transaction, &short_login(who)).await?;
                transaction.commit().await?;
                return Ok(SignedIn::Nobody { suggested_name });
            }
        },
    };
    transaction.commit().await?;
    Ok(SignedIn::As {
        actor,
        secret,
        is_new,
    })
}

async fn link(connection: &mut PgConnection, who: &Who, actor: &Actor) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO github_accounts (github_id, person_id, login)
         SELECT $1, id, $2 FROM people WHERE organisation_id = $3 AND key = $4",
    )
    .bind(who.id)
    .bind(&who.login)
    .bind(&actor.organisation_id)
    .bind(&actor.person_key)
    .execute(connection)
    .await?;
    Ok(())
}

/// Uses up the invitation and links GitHub to the invited person. Makes their account
/// when they have none.
async fn join(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    who: &Who,
    invited: Invitation,
    hash: &str,
) -> Result<(Actor, String), ApiError> {
    accounts::lock(connection, &invited.organisation_id).await?;
    // Read before the link goes, which takes them with it.
    let invited_to: Vec<String> =
        sqlx::query_scalar("SELECT workspace_id FROM invitation_workspaces WHERE person_id = $1")
            .bind(&invited.person_id)
            .fetch_all(&mut *connection)
            .await?;
    // Of two uses at once, only one finds the link to delete. By its hash, because it can
    // be replaced or withdrawn while this waits for the lock.
    let permissions: Option<Permissions> = sqlx::query_scalar(
        "DELETE FROM sign_in_links
         WHERE person_id = $1 AND encode(hash, 'hex') = $2 AND expires_at > now()
         RETURNING permissions",
    )
    .bind(&invited.person_id)
    .bind(hash)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(permissions) = permissions else {
        return Err(not_valid());
    };
    if blocking::is_blocked(connection, &invited.person_id).await? {
        return Err(not_valid());
    }
    let linked: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM github_accounts WHERE person_id = $1)")
            .bind(&invited.person_id)
            .fetch_one(&mut *connection)
            .await?;
    if linked {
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
    let is_new = added.rows_affected() == 1;
    if is_new {
        sqlx::query(
            "INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
             SELECT $1, id, $2, 'member' FROM unnest($3::text[]) AS id
             ON CONFLICT DO NOTHING",
        )
        .bind(&invited.organisation_id)
        .bind(&invited.person_id)
        .bind(&invited_to)
        .execute(&mut *connection)
        .await?;
    }
    // An account that exists keeps its own permissions, not those of the link.
    let permissions: Permissions =
        sqlx::query_scalar("SELECT permissions FROM local_accounts WHERE person_id = $1")
            .bind(&invited.person_id)
            .fetch_one(&mut *connection)
            .await?;
    end_sessions(connection, &invited.organisation_id, &invited.key, None).await?;
    let account = Account {
        person_id: invited.person_id,
        organisation_id: invited.organisation_id,
        permissions,
    };
    let (actor, secret) =
        sign_in::start_session(connection, sign_in, account, &invited.key).await?;
    link(connection, who, &actor).await?;
    let details = json!({ "github": who.login });
    let action = if is_new {
        "account.made"
    } else {
        "account.linked"
    };
    audit::record(connection, &actor, action, &invited.key, details).await?;
    Ok((actor, secret))
}

// Not limited here: GitHub already limits who gets this far.
fn check_sign_up(sign_in: &SignIn) -> Result<(), ApiError> {
    if sign_in.is_sign_up_allowed() {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "sign_up_closed",
        "Making a new organisation is not possible on this Hub",
        "Ask someone who has an account to invite you",
    ))
}

/// The login, short enough to be the name of a person or organisation.
fn short_login(who: &Who) -> String {
    who.login.trim().chars().take(90).collect()
}

/// A new person with an organisation of their own.
async fn new_organisation(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    who: &Who,
    organisation: &str,
) -> Result<(Actor, String), ApiError> {
    check_sign_up(sign_in)?;
    // Of two with one name, the second waits here and is refused.
    sqlx::query("LOCK TABLE organisations IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *connection)
        .await?;
    if is_name_taken(connection, organisation).await? {
        return Err(ApiError::conflict(
            "name_taken",
            "There is an organisation with this name already",
            "Choose another name, or ask someone there to invite you",
        ));
    }
    let organisation_id = people::ensure_organisation(connection, organisation).await?;
    add_administrator(
        connection,
        sign_in,
        who,
        &organisation_id,
        organisation,
        "signup.done",
    )
    .await
}

/// The first account on this server, in an organisation with the chosen name.
async fn set_up(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    who: &Who,
    organisation: &str,
) -> Result<(Actor, String), ApiError> {
    // Of two people who do this at once, the second waits here and is refused.
    sqlx::query("LOCK TABLE local_accounts IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *connection)
        .await?;
    let done: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM local_accounts)")
        .fetch_one(&mut *connection)
        .await?;
    if done {
        return Err(already_set_up());
    }
    // It can exist already, because the `token` command makes it too.
    let organisation_id = people::ensure_organisation(connection, organisation).await?;
    add_administrator(
        connection,
        sign_in,
        who,
        &organisation_id,
        organisation,
        "setup.done",
    )
    .await
}

/// Makes the first account of an organisation, with all permissions, and signs them in.
async fn add_administrator(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    who: &Who,
    organisation_id: &str,
    organisation: &str,
    action: &str,
) -> Result<(Actor, String), ApiError> {
    let login = short_login(who);
    let name = who.name.as_deref().map(str::trim).unwrap_or_default();
    let name: String = if name.is_empty() { &login } else { name }
        .chars()
        .take(100)
        .collect();
    let key = key_from(&login);
    // The person can exist already, because the `token` command makes people too.
    people::ensure_person(connection, organisation_id, &key).await?;
    let person_id: String = sqlx::query_scalar(
        "UPDATE people SET name = $3 WHERE organisation_id = $1 AND key = $2 RETURNING id",
    )
    .bind(organisation_id)
    .bind(&key)
    .bind(&name)
    .fetch_one(&mut *connection)
    .await?;
    sqlx::query("INSERT INTO local_accounts (person_id) VALUES ($1)")
        .bind(&person_id)
        .execute(&mut *connection)
        .await?;
    sqlx::query(
        "INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
         SELECT organisation_id, id, $2, 'admin' FROM workspaces WHERE organisation_id = $1
         ON CONFLICT (workspace_id, subject) DO UPDATE SET role = 'admin'",
    )
    .bind(organisation_id)
    .bind(&person_id)
    .execute(&mut *connection)
    .await?;
    let account = Account {
        person_id,
        organisation_id: organisation_id.to_owned(),
        permissions: None,
    };
    let (actor, secret) = sign_in::start_session(connection, sign_in, account, &key).await?;
    let details = json!({ "organisation": organisation, "name": name });
    audit::record(connection, &actor, action, &key, details).await?;
    link(connection, who, &actor).await?;
    Ok((actor, secret))
}

async fn is_name_taken(connection: &mut PgConnection, name: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM organisations WHERE lower(btrim(name)) = lower($1))",
    )
    .bind(name)
    .fetch_one(connection)
    .await
}

/// A name that is not taken, to suggest.
async fn free_name(connection: &mut PgConnection, wanted: &str) -> Result<String, ApiError> {
    for number in 1..10_000 {
        let name = match number {
            1 => wanted.to_owned(),
            _ => format!("{wanted} {number}"),
        };
        if !is_name_taken(connection, &name).await? {
            return Ok(name);
        }
    }
    Err(ApiError::internal("no free name for an organisation"))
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
