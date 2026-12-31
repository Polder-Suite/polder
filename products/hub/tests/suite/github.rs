//! Signing up and in with GitHub, with a GitHub of our own.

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
use polder_testing::Answer;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, PASSWORD, Server, assert_code, parse, redirect},
};

const CLIENT_SECRET: &str = "the-github-secret-for-tests";
const TOKEN: &str = "gho_a_token_from_github";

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
struct GitHub(Arc<Mutex<Answers>>);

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
    /// A Hub where anybody can sign up, with this GitHub.
    async fn with_hub(pool: &PgPool) -> (Self, Server) {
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
        let mut hub = Server::open_hub(pool).await;
        let app = GitHubApp::new("an-id".to_owned(), CLIENT_SECRET.to_owned());
        hub.use_github(app.at(&address)).await;
        (github, hub)
    }

    fn set_down(&self, is_down: bool) {
        self.0.lock().unwrap().is_down = is_down;
    }

    /// What someone does at GitHub with the address Hub sent them to. Returns what comes
    /// back to the page `/github`.
    fn approve(&self, start: &Value, id: i64, login: &str) -> Value {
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

    async fn sign_in(&self, browser: &Browser, hub: &Server, id: i64, login: &str) -> Answer {
        self.sign_in_with(browser, hub, id, login, json!({})).await
    }

    async fn sign_in_with(
        &self,
        browser: &Browser,
        hub: &Server,
        id: i64,
        login: &str,
        start: Value,
    ) -> Answer {
        let start = browser.ok(hub, "POST", "/v1/github/start", start).await;
        let back = self.approve(&start, id, login);
        finish(browser, hub, back).await
    }
}

async fn finish(browser: &Browser, hub: &Server, back: Value) -> Answer {
    browser.send(hub, "POST", "/v1/github/finish", back).await
}

fn assert_ok(answer: &Answer) -> &Value {
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    &answer.body
}

async fn count(hub: &Server) -> String {
    hub.text(
        "SELECT concat_ws(' ', (SELECT count(*) FROM workspaces),
            (SELECT count(*) FROM people), (SELECT count(*) FROM local_accounts),
            (SELECT count(*) FROM github_accounts))",
    )
    .await
}

#[sqlx::test(migrations = false)]
async fn someone_new_gets_a_workspace_and_opens_a_product(pool: PgPool) {
    let (github, hub) = GitHub::with_hub(&pool).await;
    let work = Server::product(&pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    let setup = noor.get(&hub, "/v1/setup").await;
    assert_eq!(
        setup,
        json!({ "needed": false, "sign_up": true, "github": true })
    );
    let start = json!({ "return_to": "/authorize?client_id=work" });
    let answer = github.sign_in_with(&noor, &hub, 1, "Noor-Dev", start).await;
    let body = assert_ok(&answer);
    assert_eq!(body["is_new"], true);
    assert_eq!(body["return_to"], "/authorize?client_id=work");
    assert_eq!(
        body["person"],
        json!({ "key": "noor-dev", "name": "Noor-Dev" })
    );
    assert_eq!(body["workspace"]["name"], "Noor-Dev");
    assert_eq!(body["has_password"], false);
    let permissions = body["permissions"].as_array().unwrap();
    assert_eq!(permissions.len(), polder_hub::PRODUCT.permissions.len());
    assert!(noor.is_in(&hub).await);
    let answer = noor.sign_in(&work, &hub).await;
    assert_eq!(assert_ok(&answer)["session"]["person"]["key"], "noor-dev");
}

#[sqlx::test(migrations = false)]
async fn only_the_id_says_who_someone_is(pool: PgPool) {
    let (github, hub) = GitHub::with_hub(&pool).await;
    github.sign_in(&Browser::default(), &hub, 1, "noor").await;
    for login in ["noor", "renamed"] {
        let answer = github.sign_in(&Browser::default(), &hub, 1, login).await;
        let body = assert_ok(&answer);
        assert_eq!(body["is_new"], false);
        assert_eq!(body["person"]["key"], "noor");
        assert_eq!(body["workspace"]["name"], "noor");
    }
    assert_eq!(count(&hub).await, "1 1 1 1");
    // Somebody else took the old login.
    let answer = github.sign_in(&Browser::default(), &hub, 2, "Noor").await;
    let body = assert_ok(&answer);
    assert_eq!(body["is_new"], true);
    assert_eq!(body["workspace"]["name"], "Noor 2");
    assert_eq!(count(&hub).await, "2 2 2 2");
}

#[sqlx::test(migrations = false)]
async fn finishes_at_the_same_time_make_no_duplicates(pool: PgPool) {
    let (github, hub) = GitHub::with_hub(&pool).await;
    // One new person twice, then two people with one login.
    for ids in [[1, 1], [2, 3]] {
        let login = format!("noor{}", ids[0]);
        let (first, second) = (Browser::default(), Browser::default());
        let (a, b) = tokio::join!(
            github.sign_in(&first, &hub, ids[0], &login),
            github.sign_in(&second, &hub, ids[1], &login),
        );
        assert_ok(&a);
        assert_ok(&b);
    }
    assert_eq!(count(&hub).await, "3 3 3 3");
}

#[sqlx::test(migrations = false)]
async fn blocked_and_closed_get_nothing(pool: PgPool) {
    let (github, mut hub) = GitHub::with_hub(&pool).await;
    github.sign_in(&Browser::default(), &hub, 1, "noor").await;
    hub.sql("INSERT INTO blocked_people (person_id) SELECT id FROM people")
        .await;
    let theirs = Browser::default();
    let answer = github.sign_in(&theirs, &hub, 1, "noor").await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_code(&answer, "no_access");
    assert!(!theirs.is_in(&hub).await);

    // The same settings, with sign-up closed.
    hub.close_sign_up().await;
    let answer = github.sign_in(&Browser::default(), &hub, 2, "eva").await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_code(&answer, "sign_up_closed");
    assert_eq!(count(&hub).await, "1 1 1 1");
}

#[sqlx::test(migrations = false)]
async fn an_invitation_joins_once_with_its_permissions(pool: PgPool) {
    let (github, hub) = GitHub::with_hub(&pool).await;
    let noor = Browser::default();
    github.sign_in(&noor, &hub, 1, "noor").await;
    let secret = noor.invitation(&hub, "eva", &["products:use"]).await;
    let start = json!({ "invitation": secret });

    // Who has a workspace keeps it, and the invitation stays.
    let other = Browser::default();
    github.sign_in(&other, &hub, 3, "sam").await;
    let answer = github
        .sign_in_with(&other, &hub, 3, "sam", start.clone())
        .await;
    assert_eq!(answer.status, StatusCode::CONFLICT);
    assert_code(&answer, "has_workspace");

    let eva = Browser::default();
    let answer = github
        .sign_in_with(&eva, &hub, 2, "eva-gh", start.clone())
        .await;
    let body = assert_ok(&answer);
    assert_eq!(body["is_new"], true);
    assert_eq!(body["workspace"]["name"], "noor");
    assert_eq!(body["person"]["key"], "eva");
    assert_eq!(body["permissions"], json!(["products:use"]));
    assert_eq!(body["has_password"], false);

    // Used up, also for who is new.
    let answer = github
        .sign_in_with(&Browser::default(), &hub, 4, "kim", start)
        .await;
    assert_code(&answer, "not_found");
    assert_eq!(count(&hub).await, "2 3 3 3");

    // No password to sign in with or to change.
    let answer = Browser::default().log_in(&hub, "eva", PASSWORD).await;
    assert_code(&answer, "wrong_login");
    let body = json!({ "current_password": PASSWORD, "new_password": PASSWORD });
    let answer = eva.send(&hub, "PUT", "/v1/session/password", body).await;
    assert_code(&answer, "wrong_password");
}

#[sqlx::test(migrations = false)]
async fn a_link_for_a_new_password_is_no_invitation(pool: PgPool) {
    let (github, hub) = GitHub::with_hub(&pool).await;
    let noor = Browser::default();
    github.sign_in(&noor, &hub, 1, "noor").await;
    let theirs = noor.invite(&hub, "eva", &["products:use"]).await;
    assert!(theirs.is_in(&hub).await);
    assert_eq!(theirs.get(&hub, "/v1/session").await["has_password"], true);
    let path = "/v1/people/eva/sign-in-link";
    let link = noor.ok(&hub, "PUT", path, json!({})).await;
    let start = json!({ "invitation": link["secret"] });
    let answer = github
        .sign_in_with(&Browser::default(), &hub, 2, "kim", start)
        .await;
    assert_code(&answer, "not_found");
    assert_eq!(count(&hub).await, "1 2 2 1");
}

#[sqlx::test(migrations = false)]
async fn a_flow_works_once_and_only_in_its_browser(pool: PgPool) {
    let (github, hub) = GitHub::with_hub(&pool).await;
    let noor = Browser::default();
    let start = noor.ok(&hub, "POST", "/v1/github/start", json!({})).await;
    let back = github.approve(&start, 1, "noor");
    let mut wrong = back.clone();
    wrong["state"] = json!("another");
    assert_code(&finish(&noor, &hub, wrong).await, "invalid_request");
    let answer = finish(&Browser::default(), &hub, back.clone()).await;
    assert_code(&answer, "invalid_request");
    assert_ok(&finish(&noor, &hub, back.clone()).await);
    assert_code(&finish(&noor, &hub, back).await, "invalid_request");

    // Too late.
    let start = noor.ok(&hub, "POST", "/v1/github/start", json!({})).await;
    let back = github.approve(&start, 1, "noor");
    hub.sql("UPDATE sign_in_flows SET expires_at = now()").await;
    assert_code(&finish(&noor, &hub, back).await, "invalid_request");

    for page in ["//evil.example", "https://evil.example"] {
        let body = json!({ "return_to": page });
        let answer = noor.send(&hub, "POST", "/v1/github/start", body).await;
        assert_code(&answer, "invalid_request");
    }
}

#[sqlx::test(migrations = false)]
async fn github_that_refuses_or_is_down_makes_nothing(pool: PgPool) {
    let (github, hub) = GitHub::with_hub(&pool).await;
    let noor = Browser::default();
    let start = noor.ok(&hub, "POST", "/v1/github/start", json!({})).await;
    let mut back = github.approve(&start, 1, "noor");
    back["code"] = json!("made-up");
    let refused = finish(&noor, &hub, back).await;
    assert_code(&refused, "github_refused");

    github.set_down(true);
    let down = github.sign_in(&noor, &hub, 1, "noor").await;
    assert_eq!(down.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_code(&down, "github_unavailable");
    for answer in [refused, down] {
        assert!(!answer.text.contains(CLIENT_SECRET), "{}", answer.text);
        assert!(!answer.text.contains(TOKEN), "{}", answer.text);
    }
    assert_eq!(count(&hub).await, "0 0 0 0");
}

#[sqlx::test(migrations = false)]
async fn with_github_a_password_makes_no_account(pool: PgPool) {
    let (_, hub) = GitHub::with_hub(&pool).await;
    let answer = Browser::default().sign_up(&hub, "acme", "noor").await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_code(&answer, "use_github");
}

#[sqlx::test(migrations = false)]
async fn without_github_there_is_nothing_to_start(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let browser = Browser::default();
    assert_eq!(browser.get(&hub, "/v1/setup").await["github"], false);
    let answer = browser
        .send(&hub, "POST", "/v1/github/start", json!({}))
        .await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    assert_code(&answer, "github_off");
}

#[sqlx::test(migrations = false)]
async fn the_upgrade_from_before_github_keeps_the_accounts(pool: PgPool) {
    polder_core::database::migrate(&pool, {
        let mut old = (polder_hub::PRODUCT.migrations)();
        old.migrations = old
            .migrations
            .iter()
            .filter(|migration| migration.version <= 5001)
            .cloned()
            .collect();
        old
    })
    .await
    .unwrap();
    sqlx::raw_sql(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_1', 'acme');
         INSERT INTO people (id, workspace_id, key, name)
         VALUES ('per_1', 'wsp_1', 'noor', 'Noor');
         INSERT INTO local_accounts (person_id, password_hash) VALUES ('per_1', 'hash');",
    )
    .execute(&pool)
    .await
    .unwrap();
    polder_core::database::migrate(&pool, (polder_hub::PRODUCT.migrations)())
        .await
        .unwrap();
    let kept: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM local_accounts), (SELECT count(*) FROM github_accounts)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept, (1, 0));
}
