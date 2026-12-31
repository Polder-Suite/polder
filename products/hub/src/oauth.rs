//! Signing in to a product, as an OpenID Connect provider. Only the code flow with PKCE.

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

use crate::{
    keys,
    products::{CODE_SECONDS, check_challenge, check_echo, proves, return_url},
};

const TOKEN_MINUTES: i64 = 5;

pub(crate) async fn installation(pool: &PgPool) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM installation")
        .fetch_one(pool)
        .await
}

pub(crate) async fn discover(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let issuer = sign_in.address(&headers)?;
    Ok(Json(json!({
        // The address can change, and another Hub can get the same one. This tells them apart.
        "polder_hub_id": installation(&pool).await?,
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
            "polder_workspace_id", "polder_workspace", "polder_admin",
        ],
    })))
}

pub(crate) async fn keys(State(pool): State<PgPool>) -> Result<Json<CoreJsonWebKeySet>, ApiError> {
    Ok(Json(keys::public(&pool).await?))
}

#[derive(Deserialize)]
pub(crate) struct Authorize {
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
pub(crate) async fn authorize(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(asked): Body<Authorize>,
) -> Result<Json<Value>, ApiError> {
    actor.require_session("Only a person who is signed in can sign in to a product")?;
    actor.require(crate::USE)?;
    let found: Option<(String, String)> = sqlx::query_as(
        "SELECT name, address FROM products
             WHERE id = $1 AND removed_at IS NULL",
    )
    .bind(&asked.client_id)
    .fetch_optional(&pool)
    .await?;
    let (name, address) = found.ok_or_else(|| {
        ApiError::not_found(
            "This product is not connected to Polder Hub",
            "Ask an administrator to connect it again from its settings",
        )
    })?;
    if asked.redirect_uri != format!("{address}{RETURN_PATH}") {
        return Err(ApiError::invalid(
            format!("{name} is opened at another address than the one that was approved"),
            format!("Open it at {address}, or connect it again from its settings"),
        ));
    }
    if asked.response_type != "code" || asked.code_challenge_method != "S256" {
        return Err(ApiError::invalid(
            "This way of signing in is not supported",
            "Use response_type=code and code_challenge_method=S256",
        ));
    }
    check_challenge(&asked.code_challenge)?;
    check_echo(&asked.state)?;
    check_echo(&asked.nonce)?;
    let code = auth::new_secret()?;
    let person = actor.person()?;
    let mut transaction = pool.begin().await?;
    sqlx::query("DELETE FROM sign_in_codes WHERE expires_at < now()")
        .execute(&mut *transaction)
        .await?;
    let inserted = sqlx::query(
        "INSERT INTO sign_in_codes
            (hash, product_id, person_id, redirect_uri, challenge, nonce, expires_at)
         SELECT $1, $2, p.id, $5, $6, $7, now() + make_interval(secs => $8)
         FROM people p
         WHERE p.workspace_id = $3 AND p.key = $4
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = p.id)",
    )
    .bind(auth::hash(&code))
    .bind(&asked.client_id)
    .bind(&actor.workspace_id)
    .bind(person)
    .bind(&asked.redirect_uri)
    .bind(&asked.code_challenge)
    .bind(&asked.nonce)
    .bind(CODE_SECONDS)
    .execute(&mut *transaction)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(ApiError::forbidden(
            "person_blocked",
            "This account is blocked",
            "Ask an administrator of Polder Hub",
        ));
    }
    let details = json!({ "name": name });
    audit::record(
        &mut transaction,
        &actor,
        "product.opened",
        &address,
        details,
    )
    .await?;
    transaction.commit().await?;
    let url = return_url(&asked.redirect_uri, &code, &asked.state);
    Ok(Json(json!({ "redirect": url })))
}

#[derive(Deserialize)]
pub(crate) struct TokenRequest {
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

#[derive(sqlx::FromRow)]
struct Code {
    person_id: String,
    redirect_uri: String,
    challenge: String,
    nonce: String,
    is_fresh: bool,
}

type HubIdToken =
    IdToken<HubClaims, CoreGenderClaim, CoreJweContentEncryptionAlgorithm, CoreJwsSigningAlgorithm>;

#[derive(sqlx::FromRow)]
struct Person {
    key: String,
    name: String,
    workspace_id: String,
    workspace: String,
    is_admin: bool,
}

/// The server of the product exchanges a code for who signed in.
pub(crate) async fn token(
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
    let product: Option<String> = sqlx::query_scalar(
        "UPDATE products SET last_contact_at = now()
         WHERE id = $1 AND secret_hash = $2 RETURNING id",
    )
    .bind(&asked.client_id)
    .bind(auth::hash(&asked.client_secret))
    .fetch_optional(&pool)
    .await?;
    let Some(product_id) = product else {
        return Ok(sign_in.count_wrong(b"client").unwrap_or_else(|| {
            let title = "This Hub does not know the product, or its secret is wrong";
            let fix = "Connect the product again from its settings";
            refuse("invalid_client", StatusCode::UNAUTHORIZED, title, fix)
        }));
    };
    // On its own, so that a code works once, also when the rest is wrong. The code of
    // another product stays, because this one has no say about it.
    let code: Option<Code> = sqlx::query_as(
        "DELETE FROM sign_in_codes WHERE hash = $1 AND product_id = $2
         RETURNING person_id, redirect_uri, challenge, nonce, expires_at > now() AS is_fresh",
    )
    .bind(auth::hash(&asked.code))
    .bind(&product_id)
    .fetch_optional(&pool)
    .await?;
    let code = code.filter(|code| {
        code.is_fresh
            && code.redirect_uri == asked.redirect_uri
            && proves(asked.code_verifier, &code.challenge)
    });
    let person = match &code {
        // They may have lost their account in the meantime.
        Some(code) => {
            sqlx::query_as::<_, Person>(
                "SELECT p.key, p.name, w.id AS workspace_id, w.name AS workspace,
                    a.permissions IS NULL AS is_admin
                 FROM people p
                 JOIN local_accounts a ON a.person_id = p.id
                 JOIN workspaces w ON w.id = p.workspace_id
                 WHERE p.id = $1
                   AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = p.id)",
            )
            .bind(&code.person_id)
            .fetch_optional(&pool)
            .await?
        }
        None => None,
    };
    let (Some(code), Some(person)) = (code, person) else {
        return Ok(sign_in.count_wrong(b"code").unwrap_or_else(|| {
            let title = "The code is used, too old or for something else";
            refuse("invalid_grant", bad, title, "Sign in again")
        }));
    };
    sqlx::query(
        "INSERT INTO product_people (product_id, person_id, last_sign_in_at)
         VALUES ($1, $2, now())
         ON CONFLICT (product_id, person_id) DO UPDATE SET last_sign_in_at = now()",
    )
    .bind(&product_id)
    .bind(&code.person_id)
    .execute(&pool)
    .await?;

    let issuer = IssuerUrl::new(sign_in.address(&headers)?).map_err(ApiError::internal)?;
    let who = StandardClaims::new(SubjectIdentifier::new(code.person_id))
        .set_name(Some(EndUserName::new(person.name).into()))
        .set_preferred_username(Some(EndUserUsername::new(person.key)));
    let workspace = HubClaims {
        polder_workspace_id: person.workspace_id,
        polder_workspace: person.workspace,
        polder_admin: person.is_admin,
    };
    let now = Utc::now();
    let claims = IdTokenClaims::<HubClaims, CoreGenderClaim>::new(
        issuer,
        vec![Audience::new(product_id)],
        now + Duration::minutes(TOKEN_MINUTES),
        now,
        who,
        workspace,
    )
    .set_nonce(Some(Nonce::new(code.nonce)));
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
