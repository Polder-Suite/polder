//! Every product in one program. The public address does not exist, so that signing in
//! only works when the calls to Hub stay in the program.
#![allow(clippy::unwrap_used)]

/// The only way into Hub, from the tests of Hub.
#[allow(dead_code)]
#[path = "../../hub/tests/suite/fake_github.rs"]
mod fake_github;

/// What the fake GitHub needs.
mod world {
    use serde_json::{Value, json};

    pub fn redirect(answer: &Value) -> &str {
        let url = answer["redirect"].as_str();
        url.unwrap_or_else(|| panic!("no redirect: {answer}"))
    }

    pub fn parse(query: &str) -> serde_json::Map<String, Value> {
        openidconnect::url::form_urlencoded::parse(query.as_bytes())
            .map(|(name, value)| (name.into_owned(), json!(value)))
            .collect()
    }
}

use std::{collections::BTreeMap, time::Duration};

use axum::{Router, http::StatusCode};
use polder_core::{
    config::{GitHubApp, Provider},
    database, server,
};
use polder_suite::{PRODUCTS, Settings, Suite};
use polder_testing::{Answer, send};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, PgPool, postgres::PgConnectOptions};

use crate::{
    fake_github::{GitHub, id_of},
    world::{parse, redirect},
};

const PUBLIC_URL: &str = "https://app.invalid";
const OTHERS: [&str; 4] = ["on-call", "catalog", "work", "docs"];

/// Each product has its own schema of the test database, in the order of [`PRODUCTS`].
async fn schemas(database: &PgPool, missing: &[&str]) -> [PgConnectOptions; 5] {
    let mut all = Vec::new();
    for product in PRODUCTS {
        let schema = product.command.replace('-', "_");
        if !missing.contains(&product.id()) {
            create_schema(database, product.id()).await;
        }
        let options = database.connect_options().as_ref().clone();
        all.push(options.options([("search_path", schema)]));
    }
    all.try_into().unwrap()
}

async fn create_schema(database: &PgPool, id: &str) {
    let sql = format!("CREATE SCHEMA polder_{}", id.replace('-', "_"));
    sqlx::query(AssertSqlSafe(sql))
        .execute(database)
        .await
        .unwrap();
}

fn start(databases: [PgConnectOptions; 5], github: GitHubApp) -> Suite {
    Suite::start(Settings {
        public_url: PUBLIC_URL.to_owned(),
        listen_addr: "127.0.0.1:0".parse().unwrap(),
        databases,
        provider: Some(Provider::GitHub(github)),
        open_sign_up: true,
        beta_limits: true,
    })
    .unwrap()
}

/// One browser for the one address.
#[derive(Default)]
struct Browser(BTreeMap<String, String>);

impl Browser {
    async fn send(&mut self, router: &Router, method: &str, path: &str, body: Value) -> Answer {
        let cookies: Vec<String> = self.0.iter().map(|(n, v)| format!("{n}={v}")).collect();
        let cookies = cookies.join("; ");
        let headers = [
            ("sec-fetch-site", "same-origin"),
            ("cookie", cookies.as_str()),
        ];
        let answer = send(router, method, path, &headers, body).await;
        for cookie in answer.headers.get_all("set-cookie") {
            let cookie = cookie.to_str().unwrap();
            assert!(cookie.contains("; Path=/;"), "{cookie}");
            assert!(cookie.contains("; Secure"), "{cookie}");
            let pair = cookie.split(';').next().unwrap();
            let (name, value) = pair.split_once('=').unwrap();
            self.0.insert(name.to_owned(), value.to_owned());
        }
        answer
    }

    async fn ok(&mut self, router: &Router, method: &str, path: &str, body: Value) -> Value {
        let answer = self.send(router, method, path, body).await;
        assert!(answer.status.is_success(), "{path}: {}", answer.text);
        answer.body
    }

    /// Signs up in Hub with GitHub, and keeps the suggested name for the organisation.
    async fn sign_up(&mut self, router: &Router, github: &GitHub, login: &str) {
        let start = self.ok(router, "POST", "/v1/login/start", json!({})).await;
        let callback = "redirect_uri=https%3A%2F%2Fapp.invalid%2Fgithub&";
        assert!(redirect(&start).contains(callback), "{start}");
        let back = github.approve(&start, id_of(login), login);
        let answer = self.ok(router, "POST", "/v1/login/finish", back).await;
        let needed = &answer["organisation_needed"];
        if !needed.is_null() {
            let body = json!({
                "state": needed["state"],
                "organisation": needed["suggested_name"],
            });
            self.ok(router, "POST", "/v1/login/organisation", body)
                .await;
        }
    }

    /// From a product to Hub and back, as the screens do it.
    async fn sign_in(&mut self, router: &Router, id: &str) {
        let path = format!("/{id}/v1/hub/sign-in");
        let start = self.ok(router, "POST", &path, json!({})).await;
        let (page, query) = redirect(&start).split_once('?').unwrap();
        assert_eq!(page, format!("{PUBLIC_URL}/authorize"));
        let mut asked = parse(query);
        asked.remove("scope");
        let own = format!("{PUBLIC_URL}/{id}/signed-in");
        assert_eq!(asked["redirect_uri"], own);
        let allowed = self
            .ok(router, "PUT", "/v1/oauth/authorize", asked.into())
            .await;
        let back = redirect(&allowed).strip_prefix(&format!("{own}?"));
        let back = parse(back.unwrap()).into();
        let path = format!("/{id}/v1/hub/finish");
        let done = self.ok(router, "POST", &path, back).await;
        assert_eq!(done["result"], "signed_in");
        assert_eq!(done["return_to"], "/");
    }

    async fn is_in(&mut self, router: &Router, prefix: &str) -> bool {
        let path = format!("{prefix}/v1/session");
        let answer = self.send(router, "GET", &path, Value::Null).await;
        answer.status == StatusCode::OK
    }
}

async fn get(router: &Router, path: &str) -> Answer {
    send(router, "GET", path, &[], Value::Null).await
}

/// Asks `/health` until it answers with `status`.
async fn health_becomes(router: &Router, status: StatusCode) -> Value {
    for _ in 0..600 {
        let answer = get(router, "/health").await;
        if answer.status == status {
            return answer.body;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("/health did not answer {status}");
}

/// The database does not exist, because nothing may need it yet.
fn without_provider(open_sign_up: bool) -> Suite {
    let nowhere: PgConnectOptions = "postgres://polder:hunter2@db.invalid/polder"
        .parse()
        .unwrap();
    Suite::start(Settings {
        public_url: PUBLIC_URL.to_owned(),
        listen_addr: "127.0.0.1:0".parse().unwrap(),
        databases: std::array::from_fn(|_| nowhere.clone()),
        provider: None,
        open_sign_up,
        beta_limits: false,
    })
    .unwrap()
}

#[tokio::test]
async fn starts_without_a_provider_and_asks_for_one() {
    let mut suite = without_provider(false);
    let health = get(&suite.router, "/health").await;
    assert_eq!(health.status, StatusCode::OK);
    assert_eq!(health.body, json!({ "status": "setup" }));

    for (method, path) in [
        ("GET", "/"),
        ("GET", "/docs/a/b"),
        ("POST", "/on-call/v1/events"),
        // Steps that do not exist.
        ("GET", "/?login=github&step=1"),
        ("GET", "/?login=github&step=5"),
        ("GET", "/?login=github&step=x"),
        ("GET", "/?login=%3Cb%3E&step=2"),
        ("GET", "/?login=%FF"),
    ] {
        let page = send(&suite.router, method, path, &[], json!({})).await;
        // Not a success, so that a script sees that its call did nothing.
        assert_eq!(page.status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert!(page.text.contains("How do people log in?"), "{path}");
        assert!(page.text.contains(PUBLIC_URL), "{path}");
        assert!(!page.text.contains("hunter2"), "{path}");
    }
    // It keeps running until it is restarted with a provider.
    let stopped = tokio::time::timeout(Duration::from_millis(50), suite.failed()).await;
    assert!(stopped.is_err());
}

/// The address in the first link with this text.
fn link(page: &str, text: &str) -> String {
    let before = page.split(text).next().unwrap();
    let address = before.rsplit("href=\"").next().unwrap();
    address.split('"').next().unwrap().replace("&amp;", "&")
}

#[tokio::test]
async fn every_way_to_log_in_can_be_clicked_through() {
    let router = without_provider(false).router;
    for (name, back, settings) in [
        ("GitHub", "/github", "GITHUB_CLIENT_ID="),
        (
            "Google",
            "/oidc",
            "OIDC_ISSUER=https://accounts.google.com\n",
        ),
        ("Microsoft", "/oidc", "/v2.0\n"),
        ("GitLab", "/oidc", "OIDC_ISSUER=https://gitlab.com\n"),
        ("Your own login provider", "/oidc", "OIDC_ISSUER="),
    ] {
        let first = get(&router, "/").await.text;
        let second = get(&router, &link(&first, &format!("<b>{name}</b>")))
            .await
            .text;
        let address = format!("<code class=\"copy\">{PUBLIC_URL}{back}</code>");
        assert!(second.contains(&address), "{name}: {second}");
        let third = get(&router, &link(&second, "I have done this")).await.text;
        assert!(third.contains(settings), "{name}: {third}");
        let last = get(&router, &link(&third, "I have done this")).await.text;
        assert!(last.contains("setup code"), "{name}: {last}");
        assert_eq!(get(&router, &link(&last, "Check again")).await.text, last);
        assert_eq!(get(&router, &link(&last, "Back")).await.text, third);
        assert_eq!(get(&router, &link(&third, "Back")).await.text, second);
        for page in [first, second, third, last] {
            assert!(!page.contains("{address}") && !page.contains("{content}"));
        }
    }

    let open = without_provider(true).router;
    let last = get(&open, "/?login=github&step=4").await.text;
    assert!(last.contains("make your organisation") && !last.contains("setup code"));
}

#[sqlx::test(migrations = false)]
async fn sign_in_once_and_use_every_product(database: PgPool) {
    let (github, app) = GitHub::start().await;
    let databases = schemas(&database, &[]).await;
    let on_call = databases[1].clone();
    let suite = start(databases, app);
    let router = &suite.router;
    health_becomes(router, StatusCode::OK).await;

    let mut noor = Browser::default();
    noor.sign_up(router, &github, "noor").await;
    for id in OTHERS {
        assert!(!noor.is_in(router, &format!("/{id}")).await);
        noor.sign_in(router, id).await;
        assert!(noor.is_in(router, &format!("/{id}")).await);
        // A product asks Hub who is there, also without the network.
        let path = format!("/{id}/v1/hub/people");
        let people = noor.ok(router, "GET", &path, Value::Null).await;
        assert_eq!(people["items"][0]["key"], "noor", "{people}");
    }
    let names: Vec<&str> = noor.0.keys().map(String::as_str).collect();
    for product in PRODUCTS {
        let cookie = format!("__Host-{}", product.command);
        assert!(names.contains(&cookie.as_str()), "{names:?}");
    }

    let session = noor
        .ok(router, "GET", "/on-call/v1/session", Value::Null)
        .await;
    let urls: Vec<&Value> = session["products"]
        .as_array()
        .unwrap()
        .iter()
        .map(|product| &product["url"])
        .collect();
    assert_eq!(
        urls,
        [
            &Value::Null,
            &json!("https://app.invalid/catalog"),
            &json!("https://app.invalid/work"),
            &json!("https://app.invalid/docs"),
            &json!("https://app.invalid"),
        ]
    );

    // A token from the command line, and the worker pages for an event.
    let pool = database::pool(on_call.clone());
    let token = server::command(
        &polder_on_call::PRODUCT,
        "polder-suite on-call",
        &on_call,
        &pool,
        "https://app.invalid/on-call",
        None,
        &["token", "noor", "service", "monitoring", "events:write"],
    )
    .await
    .unwrap();
    let steps = json!([{ "after_minutes": 0, "person": "noor", "notify": ["push"] }]);
    let policy = json!({ "name": "Default", "default": true, "steps": steps });
    noor.ok(
        router,
        "PUT",
        "/on-call/v1/escalation-policies/default",
        policy,
    )
    .await;
    let event = json!({
        "action": "trigger",
        "service": "checkout-api",
        "dedup_key": "errors",
        "severity": 2,
        "title": "Errors",
    });
    let bearer = format!("Bearer {token}");
    let headers = [("authorization", bearer.as_str())];
    let answer = send(router, "POST", "/on-call/v1/events", &headers, event).await;
    assert_eq!(answer.status, StatusCode::ACCEPTED, "{}", answer.text);
    let mut paged = 0_i64;
    for _ in 0..300 {
        paged = sqlx::query_scalar("SELECT count(*) FROM pages")
            .fetch_one(&pool)
            .await
            .unwrap();
        if paged > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(paged, 1);

    // `BETA_LIMITS` is for every product.
    for path in ["/v1/limits", "/on-call/v1/limits", "/docs/v1/limits"] {
        let limits = noor.ok(router, "GET", path, Value::Null).await;
        assert!(limits["items"].as_array().unwrap().len() > 3, "{limits}");
    }

    // Signing out of one product leaves the others alone.
    noor.ok(router, "DELETE", "/on-call/v1/session", Value::Null)
        .await;
    assert!(!noor.is_in(router, "/on-call").await);
    assert!(noor.is_in(router, "/docs").await);
    assert!(noor.is_in(router, "").await);
}

#[sqlx::test(migrations = false)]
async fn a_path_reaches_only_its_own_product(database: PgPool) {
    let (_, app) = GitHub::start().await;
    let suite = start(schemas(&database, &[]).await, app);
    let router = &suite.router;
    health_becomes(router, StatusCode::OK).await;

    // Only Hub has this one.
    const HUB_ONLY: &str = "/.well-known/openid-configuration";
    let discovery = get(router, HUB_ONLY).await;
    assert_eq!(discovery.body["issuer"], PUBLIC_URL);
    for id in OTHERS {
        let path = format!("/{id}{HUB_ONLY}");
        assert_eq!(get(router, &path).await.status, StatusCode::NOT_FOUND);
        for path in [format!("/{id}/v1/session"), format!("/{id}/v1/tokens")] {
            let answer = get(router, &path).await;
            assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{path}");
        }
        assert_eq!(
            get(router, &format!("/{id}/health")).await.body["status"],
            "ok"
        );
        for path in [format!("/{id}"), format!("/{id}/"), format!("/{id}/a/b")] {
            let answer = get(router, &path).await;
            assert_eq!(answer.status, StatusCode::OK, "{path}");
            let policy = answer.headers["content-security-policy"].to_str().unwrap();
            assert!(policy.contains("default-src 'self'"), "{path}");
        }
    }
    let answer = get(router, "/on-call/v1/alerts/alr_1?x=1").await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);

    // These are not the path of a product, so Hub gets them: it has no events.
    for path in [
        "/on-callx/v1/events",
        "/%6Fn-call/v1/events",
        "/on-call%2Fv1%2Fevents",
        "//on-call/v1/events",
        "/ON-CALL/v1/events",
        "/nothing/v1/events",
    ] {
        let answer = send(router, "POST", path, &[], json!({})).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{path}");
    }
    // On-call would ask who this is.
    let answer = send(router, "POST", "/on-call/v1/events", &[], json!({})).await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);

    // From outside, what products ask Hub still needs the secret.
    let answer = get(router, "/v1/suite/people").await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = false)]
async fn a_database_that_does_not_work_stops_only_its_product(database: PgPool) {
    let (github, app) = GitHub::start().await;
    // Docs cannot make its tables, and nothing answers for Catalog.
    let mut databases = schemas(&database, &["docs"]).await;
    let working = databases[2].clone();
    databases[2] = working.port(1);
    let suite = start(databases, app);
    let router = &suite.router;

    let mut noor = Browser::default();
    for _ in 0..600 {
        let health = get(router, "/health").await.body;
        let is_ok = |id: &str| health["products"][id] == "ok";
        if ["hub", "on-call", "work"].into_iter().all(is_ok) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let health = health_becomes(router, StatusCode::SERVICE_UNAVAILABLE).await;
    assert_eq!(
        health["products"],
        json!({
            "hub": "ok",
            "on-call": "ok",
            "catalog": "unavailable",
            "work": "ok",
            "docs": "unavailable",
        })
    );
    noor.sign_up(router, &github, "noor").await;
    noor.sign_in(router, "on-call").await;
    assert!(noor.is_in(router, "/on-call").await);

    // Docs comes back by itself.
    create_schema(&database, "docs").await;
    for _ in 0..600 {
        if get(router, "/health").await.body["products"]["docs"] == "ok" {
            noor.sign_in(router, "docs").await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("Docs did not come back");
}

#[sqlx::test(migrations = false)]
async fn a_workspace_made_in_hub_is_used_in_a_product(database: PgPool) {
    let (github, app) = GitHub::start().await;
    let suite = start(schemas(&database, &[]).await, app);
    let router = &suite.router;
    health_becomes(router, StatusCode::OK).await;

    let mut noor = Browser::default();
    noor.sign_up(router, &github, "noor").await;
    noor.sign_in(router, "work").await;
    let general = noor
        .ok(
            router,
            "PUT",
            "/work/v1/projects/PAY",
            json!({ "name": "Payments" }),
        )
        .await;
    assert_eq!(general["workspace"], "general");

    let web = json!({ "name": "Website" });
    noor.ok(router, "PUT", "/v1/workspaces/web", web).await;
    let refreshed = noor
        .ok(router, "POST", "/work/v1/hub/refresh", json!({}))
        .await;
    assert_eq!(refreshed, json!({ "refreshed": true }));
    let listed = noor
        .ok(router, "GET", "/work/v1/workspaces", Value::Null)
        .await;
    assert_eq!(listed["items"][1]["key"], "web", "{listed}");

    // Now there are two, so something new has to say which.
    let new = json!({ "name": "Shop" });
    let refused = noor.send(router, "PUT", "/work/v1/projects/WEB", new).await;
    assert_eq!(
        refused.body["code"], "workspace_required",
        "{}",
        refused.body
    );
    let new = json!({ "name": "Shop", "workspace": "web" });
    noor.ok(router, "PUT", "/work/v1/projects/WEB", new).await;
    let item = json!({ "project": "WEB", "title": "Page" });
    let made = noor
        .ok(router, "POST", "/work/v1/items", item.clone())
        .await;
    assert_eq!(made["workspace"], "web");

    noor.ok(router, "POST", "/v1/workspaces/web/archive", json!({}))
        .await;
    noor.ok(router, "POST", "/work/v1/hub/refresh", json!({}))
        .await;
    let refused = noor.send(router, "POST", "/work/v1/items", item).await;
    assert_eq!(
        refused.body["code"], "workspace_archived",
        "{}",
        refused.body
    );
    let kept = noor
        .ok(router, "GET", "/work/v1/items/WEB-1", Value::Null)
        .await;
    assert_eq!(kept["workspace"], "web");
}
