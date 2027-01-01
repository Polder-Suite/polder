//! The routes of signing in and signing up.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
};
use polder_core::{
    auth,
    config::Provider,
    domain::Name,
    error::ApiError,
    http::Body,
    hub::Flow,
    sign_in::{self, SignIn},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{
    accounts::{self, Entered, SignedIn, already_set_up},
    current,
    domain::{Wanted, Who},
    github, oidc,
};
use crate::{
    invitations::LinkHash,
    organisations,
    terms::{self, Terms},
};

/// Keeps these flows apart from signing in to a product.
const PURPOSE: &str = "provider";
/// Someone new who came back from the provider and has not named their organisation yet.
const NAMING: &str = "organisation";

/// The page of Hub that the provider sends people back to.
fn return_path(provider: &Provider) -> &'static str {
    match provider {
        Provider::GitHub(_) => "/github",
        Provider::Oidc(_) => "/oidc",
    }
}

pub(super) async fn get_setup(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
) -> Result<Json<Value>, ApiError> {
    let needed = sign_in.setup_needed(&pool).await?;
    let sign_up = sign_in.is_sign_up_allowed();
    let provider = current(&sign_in)?;
    let kind = match provider {
        Provider::GitHub(_) => "github",
        Provider::Oidc(_) => "oidc",
    };
    let provider = json!({ "kind": kind, "name": provider.name() });
    Ok(Json(
        json!({ "needed": needed, "sign_up": sign_up, "provider": provider }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Start {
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

pub(super) async fn start(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    Extension(terms): Extension<Arc<Option<Terms>>>,
    headers: HeaderMap,
    Body(asked): Body<Start>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let provider = current(&sign_in)?;
    let wanted = match (asked.setup, asked.invitation) {
        (None, None) => Wanted::SignIn,
        (None, Some(secret)) => {
            if terms.is_some() && !asked.accept_terms {
                return Err(terms::not_accepted());
            }
            Wanted::Invitation {
                hash: LinkHash::of(&secret),
                // Without terms there was nothing to accept.
                accepted: terms.is_some(),
            }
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
            Wanted::Setup(Name::parse("organisation", &setup.organisation)?)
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
        nonce: wanted.to_string(),
    };
    let state = auth::new_secret()?;
    let redirect_uri = format!("{}{}", sign_in.address(&headers)?, return_path(provider));
    // Before anything is kept, so that a provider that is down leaves nothing behind.
    let url = match provider {
        Provider::GitHub(app) => github::sign_in_url(app, &redirect_uri, &state, &flow.verifier),
        Provider::Oidc(app) => {
            oidc::sign_in_url(app, &redirect_uri, state.clone(), &flow.verifier).await?
        }
    };
    let cookie = flow
        .save(&pool, &sign_in, &headers, PURPOSE, &state)
        .await?;
    let body = Json(json!({ "redirect": url }));
    Ok(([(header::SET_COOKIE, cookie)], body).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Finish {
    state: String,
    code: String,
}

/// The page that the provider sends people back to calls this with what was in its address.
pub(super) async fn finish(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    Extension(terms): Extension<Arc<Option<Terms>>>,
    headers: HeaderMap,
    Body(asked): Body<Finish>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let provider = current(&sign_in)?;
    let flow = match Flow::take(&pool, &sign_in, &headers, PURPOSE, &asked.state).await? {
        Ok(flow) => flow,
        Err(refusal) => return Ok(refusal),
    };
    let redirect_uri = format!("{}{}", sign_in.address(&headers)?, return_path(provider));
    // Before the database is locked, because the provider can be slow.
    let who = match provider {
        Provider::GitHub(app) => {
            github::who_is(app, &redirect_uri, &flow.verifier, &asked.code).await?
        }
        Provider::Oidc(app) => {
            oidc::who_is(app, &redirect_uri, &flow.verifier, &asked.code).await?
        }
    };
    let wanted = Wanted::read(&flow.nonce).map_err(|_| ApiError::internal("cannot read a flow"))?;
    match accounts::sign_in_as(&pool, &sign_in, terms.as_ref().as_ref(), &who, wanted).await? {
        SignedIn::As(entered) => {
            signed_in(&pool, &sign_in, &headers, flow.return_to, entered).await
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
    entered: Entered,
) -> Result<Response, ApiError> {
    // Only now, so that a sign-in that is refused leaves the session alone.
    sign_in
        .end_session(&mut *pool.acquire().await?, headers)
        .await?;
    let mut body = sign_in::session_body(pool, sign_in, &entered.actor).await?;
    body["return_to"] = json!(return_to);
    body["is_new"] = json!(entered.is_new);
    let mut response = Json(body).into_response();
    sign_in.add_session_cookie(&mut response, &entered.secret)?;
    Ok(response)
}

/// Keeps who the provider said this is, for this browser and for a short while, until the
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
        nonce: serde_json::to_string(&who).map_err(|_| ApiError::internal("cannot keep a flow"))?,
    };
    let state = auth::new_secret()?;
    let cookie = flow.save(pool, sign_in, headers, NAMING, &state).await?;
    needed["state"] = json!(state);
    let body = Json(json!({ "organisation_needed": needed }));
    Ok(([(header::SET_COOKIE, cookie)], body).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MakeOrganisation {
    /// From the answer of `finish`.
    state: String,
    organisation: String,
    /// On an installation that has terms.
    #[serde(default)]
    accept_terms: bool,
}

/// Makes the organisation of someone new, with the name they chose, and signs them in.
pub(super) async fn make_organisation(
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
    let name = Name::parse("organisation", &asked.organisation)?;
    let flow = match Flow::take(&pool, &sign_in, &headers, NAMING, &asked.state).await? {
        Ok(flow) => flow,
        Err(refusal) => return Ok(refusal),
    };
    let who: Who =
        serde_json::from_str(&flow.nonce).map_err(|_| ApiError::internal("cannot read a flow"))?;
    let mut transaction = pool.begin().await?;
    organisations::lock_accounts(&mut transaction).await?;
    // They can have got an account in the meantime, such as in another tab.
    let entered = match organisations::last_used(&mut transaction, &who.provider, &who.subject)
        .await?
    {
        Some(person_id) => accounts::enter(&mut transaction, &sign_in, &person_id).await?,
        None => match accounts::new_organisation(&mut transaction, &sign_in, &who, &name).await {
            Ok(entered) => {
                if let (Some(terms), Some(key)) = (terms.as_ref(), &entered.actor.person_key) {
                    let organisation_id = &entered.actor.organisation_id;
                    terms::record(&mut transaction, terms, organisation_id, key).await?;
                }
                entered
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
    signed_in(&pool, &sign_in, &headers, flow.return_to, entered).await
}
