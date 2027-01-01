//! An OpenID Connect provider of our own.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Form, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{Duration, Utc};
use ed25519_dalek::{
    SigningKey,
    pkcs8::{EncodePrivateKey, spki::der::pem::LineEnding},
};
use openidconnect::{
    Audience, EmptyAdditionalClaims, EndUserUsername, IssuerUrl, Nonce, PkceCodeChallenge,
    PkceCodeVerifier, PrivateSigningKey, StandardClaims, SubjectIdentifier,
    core::{
        CoreEdDsaPrivateSigningKey, CoreIdToken, CoreIdTokenClaims, CoreJsonWebKeySet,
        CoreJwsSigningAlgorithm,
    },
};
use polder_core::config::OidcApp;
use serde_json::{Value, json};

use crate::world::{parse, redirect};

const CLIENT_SECRET: &str = "the-oidc-secret-for-tests";

#[derive(Clone)]
struct Code {
    challenge: String,
    redirect_uri: String,
    nonce: String,
    subject: String,
    login: String,
}

#[derive(Default)]
struct Answers {
    address: String,
    codes: HashMap<String, Code>,
    next: u32,
    /// Put in the ID token in place of the nonce that was asked for.
    wrong_nonce: bool,
}

#[derive(Clone, Default)]
pub struct Oidc(Arc<Mutex<Answers>>);

fn key() -> CoreEdDsaPrivateSigningKey {
    let pem = SigningKey::from_bytes(&[7; 32])
        .to_pkcs8_pem(LineEnding::LF)
        .unwrap();
    CoreEdDsaPrivateSigningKey::from_ed25519_pem(&pem, None).unwrap()
}

async fn discover(State(oidc): State<Oidc>) -> Json<Value> {
    let address = oidc.0.lock().unwrap().address.clone();
    Json(json!({
        "issuer": address,
        "authorization_endpoint": format!("{address}/authorize"),
        "token_endpoint": format!("{address}/token"),
        "jwks_uri": format!("{address}/keys"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["EdDSA"],
    }))
}

async fn keys() -> Json<CoreJsonWebKeySet> {
    Json(CoreJsonWebKeySet::new(vec![key().as_verification_key()]))
}

async fn exchange(
    State(oidc): State<Oidc>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let mut answers = oidc.0.lock().unwrap();
    let field = |name: &str| form.get(name).cloned().unwrap_or_default();
    let is_client = headers
        .get("authorization")
        .is_some_and(|value| value.to_str().unwrap().starts_with("Basic "));
    let found = answers.codes.remove(&field("code")).filter(|code| {
        let verifier = PkceCodeVerifier::new(field("code_verifier"));
        let challenge = PkceCodeChallenge::from_code_verifier_sha256(&verifier);
        is_client
            && field("redirect_uri") == code.redirect_uri
            && challenge.as_str() == code.challenge
    });
    let Some(code) = found else {
        let refusal = Json(json!({ "error": "invalid_grant" }));
        return (StatusCode::BAD_REQUEST, refusal).into_response();
    };
    let nonce = match answers.wrong_nonce {
        true => "another".to_owned(),
        false => code.nonce,
    };
    let claims = CoreIdTokenClaims::new(
        IssuerUrl::new(answers.address.clone()).unwrap(),
        vec![Audience::new("an-id".to_owned())],
        Utc::now() + Duration::minutes(5),
        Utc::now(),
        StandardClaims::new(SubjectIdentifier::new(code.subject))
            .set_preferred_username(Some(EndUserUsername::new(code.login))),
        EmptyAdditionalClaims {},
    )
    .set_nonce(Some(Nonce::new(nonce)));
    let algorithm = CoreJwsSigningAlgorithm::EdDsa;
    let token = CoreIdToken::new(claims, &key(), algorithm, None, None).unwrap();
    Json(json!({
        "access_token": "an-access-token",
        "token_type": "Bearer",
        "id_token": token.to_string(),
    }))
    .into_response()
}

impl Oidc {
    pub async fn start() -> (Self, OidcApp) {
        let oidc = Self::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        oidc.0.lock().unwrap().address = address.clone();
        let router = Router::new()
            .route("/.well-known/openid-configuration", get(discover))
            .route("/keys", get(keys))
            .route("/token", post(exchange))
            .with_state(oidc.clone());
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let (id, secret, name) = ("an-id", CLIENT_SECRET, "Acme login");
        let app = OidcApp::new(address, id.to_owned(), secret.to_owned(), name.to_owned());
        (oidc, app)
    }

    pub fn answer_with_wrong_nonce(&self) {
        self.0.lock().unwrap().wrong_nonce = true;
    }

    /// What someone does at the provider with the address Hub sent them to. Returns what
    /// comes back to the page `/oidc`.
    pub fn approve(&self, start: &Value, subject: &str, login: &str) -> Value {
        let (address, query) = redirect(start).split_once('?').unwrap();
        let asked = parse(query);
        let value = |name: &str| asked[name].as_str().unwrap().to_owned();
        let mut answers = self.0.lock().unwrap();
        assert_eq!(address, format!("{}/authorize", answers.address));
        assert_eq!(value("scope"), "openid profile");
        assert_eq!(value("code_challenge_method"), "S256");
        answers.next += 1;
        let code = format!("code-{}", answers.next);
        let asked_code = Code {
            challenge: value("code_challenge"),
            redirect_uri: value("redirect_uri"),
            nonce: value("nonce"),
            subject: subject.to_owned(),
            login: login.to_owned(),
        };
        assert!(asked_code.redirect_uri.ends_with("/oidc"));
        answers.codes.insert(code.clone(), asked_code);
        json!({ "state": value("state"), "code": code })
    }
}
