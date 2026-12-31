//! A GitHub of our own, which is the only way into Hub.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Form, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
};
use openidconnect::{PkceCodeChallenge, PkceCodeVerifier};
use polder_core::config::GitHubApp;
use serde_json::{Value, json};

use crate::world::{parse, redirect};

pub const CLIENT_SECRET: &str = "the-github-secret-for-tests";
pub const TOKEN: &str = "gho_a_token_from_github";

/// What GitHub knows about one code.
#[derive(Clone)]
struct Code {
    challenge: String,
    redirect_uri: String,
    user: Value,
}

#[derive(Default)]
struct Answers {
    codes: HashMap<String, Code>,
    /// The user of the token that was handed out, by the code it came from.
    users: HashMap<String, Value>,
    next: u32,
    is_down: bool,
}

#[derive(Clone, Default)]
pub struct GitHub(Arc<Mutex<Answers>>);

/// The number of the account at GitHub with this login, for tests that need no other.
pub fn id_of(login: &str) -> i64 {
    login
        .bytes()
        .fold(7, |id, byte| (id * 31 + i64::from(byte)) % 1_000_000_007)
}

async fn exchange(
    State(github): State<GitHub>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> impl IntoResponse {
    let mut answers = github.0.lock().unwrap();
    if answers.is_down {
        return (StatusCode::BAD_GATEWAY, Json(json!({})));
    }
    let field = |name: &str| form.get(name).cloned().unwrap_or_default();
    let found = answers.codes.remove(&field("code")).filter(|code| {
        let verifier = PkceCodeVerifier::new(field("code_verifier"));
        let challenge = PkceCodeChallenge::from_code_verifier_sha256(&verifier);
        headers["accept"] == "application/json"
            && field("client_id") == "an-id"
            && field("client_secret") == CLIENT_SECRET
            && field("redirect_uri") == code.redirect_uri
            && challenge.as_str() == code.challenge
    });
    let Some(code) = found else {
        let refusal = json!({ "error": "bad_verification_code" });
        return (StatusCode::OK, Json(refusal));
    };
    let token = format!("{TOKEN}_{}", field("code"));
    answers.users.insert(token.clone(), code.user);
    (StatusCode::OK, Json(json!({ "access_token": token })))
}

async fn user(State(github): State<GitHub>, headers: HeaderMap) -> impl IntoResponse {
    let answers = github.0.lock().unwrap();
    let token = headers["authorization"].to_str().unwrap();
    let token = token.strip_prefix("Bearer ").unwrap();
    match answers.users.get(token) {
        Some(user) if headers["user-agent"] == "polder-hub" => (StatusCode::OK, Json(user.clone())),
        _ => (StatusCode::UNAUTHORIZED, Json(json!({}))),
    }
}

impl GitHub {
    /// Returns it with the settings of a Hub that uses it.
    pub async fn start() -> (Self, GitHubApp) {
        let github = Self::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new()
            .route("/login/oauth/access_token", post(exchange))
            .route("/user", get(user))
            .with_state(github.clone());
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let app = GitHubApp::new("an-id".to_owned(), CLIENT_SECRET.to_owned());
        (github, app.at(&address))
    }

    pub fn set_down(&self, is_down: bool) {
        self.0.lock().unwrap().is_down = is_down;
    }

    /// What someone does at GitHub with the address Hub sent them to. Returns what comes
    /// back to the page `/github`.
    pub fn approve(&self, start: &Value, id: i64, login: &str) -> Value {
        let (path, query) = redirect(start).split_once('?').unwrap();
        assert!(path.ends_with("/login/oauth/authorize"), "{path}");
        let asked = parse(query);
        assert_eq!(asked["client_id"], "an-id");
        assert_eq!(asked["code_challenge_method"], "S256");
        assert!(!asked.contains_key("scope"));
        let text = |name: &str| asked[name].as_str().unwrap().to_owned();
        let mut answers = self.0.lock().unwrap();
        answers.next += 1;
        let code = format!("code-{}", answers.next);
        let found = Code {
            challenge: text("code_challenge"),
            redirect_uri: text("redirect_uri"),
            user: json!({ "id": id, "login": login, "name": null }),
        };
        answers.codes.insert(code.clone(), found);
        json!({ "state": asked["state"], "code": code })
    }
}
