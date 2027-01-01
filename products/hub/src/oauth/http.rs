//! The routes of the provider.

use std::sync::Arc;

use axum::{
    Extension, Form, Json,
    extract::{State, rejection::FormRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{Duration, Utc};
use openidconnect::{
    AccessToken, Audience, EndUserName, EndUserUsername, IdToken, IdTokenClaims, IssuerUrl, Nonce,
    StandardClaims, SubjectIdentifier,
    core::{
        CoreGenderClaim, CoreJsonWebKeySet, CoreJweContentEncryptionAlgorithm,
        CoreJwsSigningAlgorithm,
    },
};
use polder_core::{
    audit,
    auth::{self, Actor},
    error::ApiError,
    http::Body,
    hub::HubClaims,
    sign_in::{RETURN_PATH, SignIn},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{
    domain::{Challenge, Echo, return_url},
    keys,
    store::{self, NewCode},
};
use crate::products;

const TOKEN_MINUTES: i64 = 5;

pub(super) async fn discover(
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let issuer = sign_in.address(&headers)?;
    Ok(Json(json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/authorize"),
        "token_endpoint": format!("{issuer}/v1/oauth/token"),
        "jwks_uri": format!("{issuer}/v1/oauth/keys"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["EdDSA"],
        "token_endpoint_auth_methods_supported": ["client_secret_post"],
        "code_challenge_methods_supported": ["S256"],
        "scopes_supported": ["openid", "profile"],
        "claims_supported": [
            "sub", "name", "preferred_username",
            "polder_organisation_id", "polder_organisation", "polder_admin",
        ],
    })))
}

pub(super) async fn keys(State(pool): State<PgPool>) -> Result<Json<CoreJsonWebKeySet>, ApiError> {
    Ok(Json(keys::public(&pool).await?))
}

#[derive(Deserialize)]
pub(super) struct Authorize {
    client_id: String,
    redirect_uri: String,
    response_type: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    nonce: String,
    #[serde(default)]
    code_challenge: String,
    #[serde(default)]
    code_challenge_method: String,
}

/// The page `/authorize` calls this with what was in its address. The session cookie does
/// not come along when a browser arrives from a product, but it does with a call from our
/// own page. A mistake is shown there and never sends anybody anywhere.
pub(super) async fn authorize(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(asked): Body<Authorize>,
) -> Result<Json<Value>, ApiError> {
    actor.require_session("Only a person who is signed in can sign in to a product")?;
    actor.require(crate::USE)?;
    let product = products::find(&sign_in, &asked.client_id).ok_or_else(|| {
        ApiError::not_found(
            "Polder Hub does not know this product",
            "Ask whoever runs the server to set the address of the product on Hub",
        )
    })?;
    let (name, address) = (product.name, product.address);
    if asked.redirect_uri != format!("{address}{RETURN_PATH}") {
        return Err(ApiError::invalid(
            format!("{name} is opened at another address than the one Hub knows"),
            format!("Open it at {address}"),
        ));
    }
    if asked.response_type != "code" || asked.code_challenge_method != "S256" {
        return Err(ApiError::invalid(
            "This way of signing in is not supported",
            "Use response_type=code and code_challenge_method=S256",
        ));
    }
    let challenge = Challenge::parse(asked.code_challenge)?;
    let state = Echo::parse(asked.state)?;
    let nonce = Echo::parse(asked.nonce)?;
    let code = auth::new_secret()?;
    let person = actor.person()?;
    let mut transaction = pool.begin().await?;
    store::forget_old(&mut transaction).await?;
    let new = NewCode {
        client_id: product.id,
        redirect_uri: &asked.redirect_uri,
        challenge: &challenge,
        nonce: &nonce,
    };
    if !store::add(&mut transaction, &actor, person, &code, &new).await? {
        return Err(ApiError::forbidden(
            "person_blocked",
            "This account is blocked",
            "Ask an administrator of Polder Hub",
        ));
    }
    let details = json!({ "name": name });
    audit::record(&mut transaction, &actor, "product.opened", address, details).await?;
    transaction.commit().await?;
    let url = return_url(&asked.redirect_uri, &code, &state);
    Ok(Json(json!({ "redirect": url })))
}

#[derive(Deserialize)]
pub(super) struct TokenRequest {
    grant_type: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    client_secret: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    code_verifier: String,
}

/// A problem like everywhere, with the `error` that OAuth asks for next to it.
fn refuse(error: &'static str, status: StatusCode, title: &str, fix: &str) -> Response {
    let mut body = ApiError::new(status, error, title, fix).body();
    body["error"] = json!(error);
    body["error_description"] = json!(title);
    (status, Json(body)).into_response()
}

type HubIdToken =
    IdToken<HubClaims, CoreGenderClaim, CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm>;

/// The server of the product exchanges a code for who signed in.
pub(super) async fn token(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    form: Result<Form<TokenRequest>, FormRejection>,
) -> Result<Response, ApiError> {
    let bad = StatusCode::BAD_REQUEST;
    let Ok(Form(asked)) = form else {
        let title = "The request is not a form with a grant_type";
        return Ok(refuse("invalid_request", bad, title, "Send form fields"));
    };
    if asked.grant_type != "authorization_code" {
        let title = "This grant type is not supported";
        let fix = "Use authorization_code";
        return Ok(refuse("unsupported_grant_type", bad, title, fix));
    }
    let secret = sign_in.suite_secret()?;
    if products::find(&sign_in, &asked.client_id).is_none() || !secret.matches(&asked.client_secret)
    {
        return Ok(sign_in.count_wrong(b"client").unwrap_or_else(|| {
            let title = "This Hub does not know the product, or the secret is wrong";
            let fix = "Set the same SUITE_SECRET for Hub and the product, and its address on Hub";
            refuse("invalid_client", StatusCode::UNAUTHORIZED, title, fix)
        }));
    }
    let code = store::take(&pool, &asked.code, &asked.client_id).await?;
    let code = code.filter(|code| {
        code.is_fresh
            && code.redirect_uri == asked.redirect_uri
            && code.challenge.is_proved_by(asked.code_verifier)
    });
    let person = match &code {
        // They may have lost their account in the meantime.
        Some(code) => store::find_person(&pool, &code.person_id).await?,
        None => None,
    };
    let (Some(code), Some(person)) = (code, person) else {
        return Ok(sign_in.count_wrong(b"code").unwrap_or_else(|| {
            let title = "The code is used, too old or for something else";
            refuse("invalid_grant", bad, title, "Sign in again")
        }));
    };
    let issuer = IssuerUrl::new(sign_in.address(&headers)?).map_err(ApiError::internal)?;
    let who = StandardClaims::new(SubjectIdentifier::new(code.person_id))
        .set_name(Some(EndUserName::new(person.name).into()))
        .set_preferred_username(Some(EndUserUsername::new(person.key)));
    let organisation = HubClaims {
        polder_organisation_id: person.organisation_id,
        polder_organisation: person.organisation,
        polder_admin: person.is_admin,
    };
    let now = Utc::now();
    let claims = IdTokenClaims::<HubClaims, CoreGenderClaim>::new(
        issuer,
        vec![Audience::new(asked.client_id)],
        now + Duration::minutes(TOKEN_MINUTES),
        now,
        who,
        organisation,
    )
    .set_nonce(Some(Nonce::new(code.nonce.into_string())));
    // The standard asks for one. It opens nothing here, so it is not even stored.
    let access = AccessToken::new(auth::new_secret()?);
    let key = keys::signing(&pool).await?;
    let algorithm = CoreJwsSigningAlgorithm::EdDsa;
    let id_token = HubIdToken::new(claims, &key, algorithm, Some(&access), None)
        .map_err(|_| ApiError::internal("a token cannot be signed"))?;
    Ok(Json(json!({
        "access_token": access.secret(),
        "token_type": "Bearer",
        "expires_in": TOKEN_MINUTES * 60,
        "id_token": id_token.to_string(),
    }))
    .into_response())
}
