//! Asking GitHub who someone is.

use axum::http::{Method, Request, StatusCode, header};
use openidconnect::{PkceCodeChallenge, PkceCodeVerifier, url::form_urlencoded};
use polder_core::{config::GitHubApp, error::ApiError, hub::call, sign_in::SignIn};
use serde::{Deserialize, de::DeserializeOwned};

use super::domain::{Login, Who};

const USER_AGENT: &str = "polder-hub";

/// The server does not start without it.
pub(super) fn app(sign_in: &SignIn) -> Result<&GitHubApp, ApiError> {
    sign_in
        .github()
        .ok_or_else(|| ApiError::internal("GitHub is not set up"))
}

/// Where the browser goes to sign in at GitHub.
pub(super) fn sign_in_url(
    app: &GitHubApp,
    redirect_uri: &str,
    state: &str,
    verifier: &str,
) -> String {
    let challenge =
        PkceCodeChallenge::from_code_verifier_sha256(&PkceCodeVerifier::new(verifier.to_owned()));
    let query = form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("client_id", app.client_id.as_str()),
            ("redirect_uri", redirect_uri),
            ("state", state),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ])
        .finish();
    format!("{}/login/oauth/authorize?{query}", app.site)
}

#[derive(Deserialize)]
struct Token {
    access_token: Option<String>,
}

/// What GitHub knows about the owner of a token.
#[derive(Deserialize)]
struct User {
    id: i64,
    login: String,
    name: Option<String>,
}

pub(super) fn unavailable(cause: &str) -> ApiError {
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

pub(super) async fn who_is(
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
    let user: User = ask(&app.api, request, String::new()).await?;
    let login = Login::try_from(user.login).map_err(|_| unavailable("there is no login"))?;
    Ok(Who {
        id: user.id,
        login,
        name: user.name,
    })
}
