//! The products of this installation, from their addresses in the configuration, and what
//! their servers may ask.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use openidconnect::{PkceCodeChallenge, PkceCodeVerifier, url::form_urlencoded};
use polder_core::{
    auth::{self, Actor},
    error::ApiError,
    http::Body,
    sign_in::SignIn,
    suite::InstalledProduct,
    theme,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;

/// Long enough for a browser to go back and a server to ask.
pub(crate) const CODE_SECONDS: i32 = 60;

#[derive(Serialize)]
pub(crate) struct Configured<'a> {
    /// Also the client id.
    id: &'a str,
    pub name: &'a str,
    /// People are only ever sent back to this address.
    pub address: &'a str,
}

/// Those with an address. Hub has none for itself.
fn configured(products: &[InstalledProduct]) -> impl Iterator<Item = Configured<'_>> {
    products.iter().filter_map(|product| {
        Some(Configured {
            id: product.key(),
            name: product.name(),
            address: product.url()?,
        })
    })
}

pub(crate) fn find<'a>(sign_in: &'a SignIn, client_id: &str) -> Option<Configured<'a>> {
    configured(sign_in.products()).find(|product| product.id == client_id)
}

pub(crate) async fn list(
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    actor.require(crate::USE)?;
    let items: Vec<Configured> = configured(sign_in.products()).collect();
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

/// The form of a PKCE challenge: SHA-256 in base64url without padding.
pub(crate) fn check_challenge(challenge: &str) -> Result<(), ApiError> {
    let is_valid = challenge.len() == 43
        && challenge
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    is_valid.then_some(()).ok_or_else(|| {
        ApiError::invalid("The challenge is not valid", "Start again from the product")
    })
}

/// Comes back unchanged, so any short text is fine.
pub(crate) fn check_echo(text: &str) -> Result<(), ApiError> {
    if (1..=500).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(())
    } else {
        Err(ApiError::invalid(
            "The state or nonce is missing or not valid",
            "Start again from the product",
        ))
    }
}

pub(crate) fn proves(verifier: String, challenge: &str) -> bool {
    let verifier = PkceCodeVerifier::new(verifier);
    // The library panics on a length outside the standard.
    (43..=128).contains(&verifier.secret().len())
        && PkceCodeChallenge::from_code_verifier_sha256(&verifier).as_str() == challenge
}

/// Where the browser goes with a code. Only ever the page of the product for this.
pub(crate) fn return_url(redirect_uri: &str, code: &str, state: &str) -> String {
    let query = form_urlencoded::Serializer::new(String::new())
        .append_pair("code", code)
        .append_pair("state", state)
        .finish();
    format!("{redirect_uri}?{query}")
}

#[derive(Serialize, sqlx::FromRow)]
struct Person {
    subject: String,
    key: String,
    name: String,
    organisation_id: String,
    blocked: bool,
    deleted: bool,
}

/// The answer for a call without `SUITE_SECRET`, or nothing when it is right.
fn refused(sign_in: &SignIn, headers: &HeaderMap) -> Result<Option<Response>, ApiError> {
    let secret = auth::bearer(headers).unwrap_or_default();
    if sign_in.suite_secret()?.matches(secret) {
        return Ok(None);
    }
    sign_in.count_wrong(b"product").map_or_else(
        || {
            Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "wrong_secret",
                "This Hub does not accept the secret",
                "Set the same SUITE_SECRET for Hub and every product",
            ))
        },
        |answer| Ok(Some(answer)),
    )
}

/// For the server of a product, so that someone there can give people access and see who
/// was blocked. Never more than these fields.
pub(crate) async fn people(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(answer) = refused(&sign_in, &headers)? {
        return Ok(answer);
    }
    let people: Vec<Person> = sqlx::query_as(
        // A deleted one counts as blocked for a product that does not know deleting.
        "SELECT p.id AS subject, p.key, p.name, p.organisation_id,
            b.person_id IS NOT NULL OR p.deleted_at IS NOT NULL AS blocked,
            p.deleted_at IS NOT NULL AS deleted
         FROM people p
         LEFT JOIN blocked_people b ON b.person_id = p.id
         ORDER BY p.name, p.key",
    )
    .fetch_all(&pool)
    .await?;
    let deleted: Vec<String> = sqlx::query_scalar("SELECT id FROM deleted_organisations")
        .fetch_all(&pool)
        .await?;
    Ok(Json(json!({ "people": people, "deleted_organisations": deleted })).into_response())
}

/// For the server of a product, which keeps a copy of them.
pub(crate) async fn workspaces(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(answer) = refused(&sign_in, &headers)? {
        return Ok(answer);
    }
    let workspaces = polder_core::workspaces::all_for_products(&pool).await?;
    Ok(Json(workspaces).into_response())
}

/// For the server of a product, when someone chooses a theme there.
pub(crate) async fn set_theme(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Path(subject): Path<String>,
    Body(choice): Body<theme::Choice>,
) -> Result<Response, ApiError> {
    if let Some(answer) = refused(&sign_in, &headers)? {
        return Ok(answer);
    }
    let mut connection = pool.acquire().await?;
    let is_known: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM people WHERE id = $1 AND deleted_at IS NULL)",
    )
    .bind(&subject)
    .fetch_one(&mut *connection)
    .await?;
    if !is_known {
        return Err(ApiError::not_found(
            "There is no such person",
            "Sign in to the product again",
        ));
    }
    theme::save(&mut connection, &subject, choice.theme).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_challenge_belongs_to_one_verifier() {
        // The example of RFC 7636.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(check_challenge(challenge).is_ok());
        assert!(proves(verifier.to_owned(), challenge));
        assert!(!proves(verifier.replace('d', "e"), challenge));
        assert!(!proves(String::new(), challenge));
        assert!(!proves("a".repeat(1000), challenge));
        // As with the method `plain`, where the challenge is the verifier itself.
        assert!(!proves(challenge.to_owned(), challenge));
        assert!(check_challenge("short").is_err());
    }
}
