//! The first account, and signing in with a password.

use axum::http::StatusCode;
use polder_core::sign_in::SignIn;
use polder_hub::PRODUCT;
use polder_testing::send;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::site::{PASSWORD, SAME_SITE, Site, cookies};

impl Site {
    async fn count(&self, table: &'static str) -> i64 {
        sqlx::query_scalar(match table {
            "people" => "SELECT count(*) FROM people",
            _ => "SELECT count(*) FROM workspaces",
        })
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }
}

#[sqlx::test(migrations = false)]
async fn setup_works_once(pool: PgPool) {
    let site = Site::new(pool).await;
    let needed = site.send("GET", "/v1/setup", "", Value::Null).await;
    assert_eq!(
        needed.body,
        json!({ "needed": true, "sign_up": false, "github": false })
    );

    let answer = site.set_up().await;
    let session = json!({
        "product": "Polder Hub",
        "workspace": { "name": "acme" },
        "person": { "key": "noor", "name": "Noor de Vries" },
        "permissions": PRODUCT.permissions,
        "products": [],
        "has_password": true,
    });
    assert_eq!(answer.body, session);
    for cookie in answer.headers.get_all("set-cookie") {
        let cookie = cookie.to_str().unwrap();
        assert!(cookie.starts_with("polder-hub"));
        assert!(cookie.contains("; Path=/; "));
        assert!(cookie.ends_with("; HttpOnly; SameSite=Strict"));
    }
    let cookie = cookies(&answer);
    let again = site.send("GET", "/v1/session", &cookie, Value::Null).await;
    assert_eq!(again.body, session);

    let needed = site.send("GET", "/v1/setup", "", Value::Null).await;
    assert_eq!(
        needed.body,
        json!({ "needed": false, "sign_up": false, "github": false })
    );
    let answer = site.send("POST", "/v1/setup", "", site.account()).await;
    assert_eq!(answer.status, StatusCode::CONFLICT);
    assert_eq!(answer.body["code"], "already_set_up");
    // After a restart there is no new code.
    assert_eq!(Site::new(site.pool).await.code, "");
}

#[sqlx::test(migrations = false)]
async fn only_one_of_two_setups_at_once_wins(pool: PgPool) {
    let site = Site::new(pool).await;
    let mut other = site.account();
    other["key"] = json!("eva");
    let (a, b) = tokio::join!(
        site.send("POST", "/v1/setup", "", site.account()),
        site.send("POST", "/v1/setup", "", other)
    );
    let mut statuses = [a.status, b.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::CREATED, StatusCode::CONFLICT]);
    assert_eq!(site.count("people").await, 1);
}

#[sqlx::test(migrations = false)]
async fn setup_uses_the_workspace_and_person_that_exist(pool: PgPool) {
    let site = Site::new(pool).await;
    sqlx::raw_sql(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_1', 'acme');
         INSERT INTO people (id, workspace_id, key, name) VALUES ('per_1', 'wsp_1', 'noor', 'noor');",
    )
    .execute(&site.pool)
    .await
    .unwrap();
    let answer = site.set_up().await;
    assert_eq!(answer.body["person"]["name"], "Noor de Vries");
    assert_eq!(site.count("people").await, 1);
    assert_eq!(site.count("workspaces").await, 1);
}

#[sqlx::test(migrations = false)]
async fn a_wrong_setup_code_is_refused(pool: PgPool) {
    let site = Site::new(pool).await;
    let mut wrong = site.account();
    wrong["code"] = json!("0000-0000-0000-0000");
    for _ in 0..10 {
        let answer = site.send("POST", "/v1/setup", "", wrong.clone()).await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN);
        assert_eq!(answer.body["code"], "wrong_code");
    }
    let answer = site.send("POST", "/v1/setup", "", wrong).await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(answer.headers.contains_key("retry-after"));

    // Those guesses do not stop the owner, who types the code in their own way.
    let mut right = site.account();
    right["code"] = json!(site.code.to_lowercase().replace('-', " "));
    let answer = site.send("POST", "/v1/setup", "", right).await;
    assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);
}

#[sqlx::test(migrations = false)]
async fn setup_explains_mistakes_and_changes_nothing(pool: PgPool) {
    let site = Site::new(pool).await;
    for (field, value) in [
        ("password", "elevenchars".to_owned()),
        ("password", "x".repeat(201)),
        ("workspace", "  ".to_owned()),
        ("name", String::new()),
        ("key", "Noor de Vries".to_owned()),
    ] {
        let mut account = site.account();
        account[field] = json!(value);
        let answer = site.send("POST", "/v1/setup", "", account).await;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{field}");
        assert!(!answer.text.contains("elevenchars"));
    }
    assert_eq!(site.count("workspaces").await, 0);
    site.set_up().await;
}

#[sqlx::test(migrations = false)]
async fn before_the_tables_exist_the_server_is_not_ready(pool: PgPool) {
    let router = (PRODUCT.router)(pool, SignIn::new(&PRODUCT, None));
    let account = json!({
        "code": "x", "workspace": "acme", "key": "noor", "name": "Noor", "password": PASSWORD,
    });
    let login = json!({ "key": "noor", "password": PASSWORD });
    for (method, path, body) in [
        ("GET", "/v1/setup", Value::Null),
        ("POST", "/v1/setup", account),
        ("POST", "/v1/session", login),
    ] {
        let answer = send(&router, method, path, &[SAME_SITE], body).await;
        assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert_eq!(answer.headers["content-type"], "application/problem+json");
        assert_eq!(answer.body["code"], "not_ready");
    }
}

#[sqlx::test(migrations = false)]
async fn signing_in_needs_the_right_password(pool: PgPool) {
    let site = Site::new(pool).await;
    site.set_up().await;
    let wrong = site.log_in("", "wrong horse battery").await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong.body["code"], "wrong_login");
    assert!(!wrong.headers.contains_key("set-cookie"));
    // Every mistake gets the same answer.
    for body in [
        json!({ "key": "ghost", "password": PASSWORD }),
        json!({ "key": "noor", "password": PASSWORD, "workspace": "other" }),
    ] {
        let answer = site.send("POST", "/v1/session", "", body).await;
        assert_eq!(answer.status, wrong.status);
        assert_eq!(answer.body, wrong.body);
    }

    for workspace in [Value::Null, json!(""), json!("acme")] {
        let body = json!({ "key": "noor", "password": PASSWORD, "workspace": workspace });
        let answer = site.send("POST", "/v1/session", "", body).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        assert_eq!(answer.body["person"]["key"], "noor");
        let cookie = cookies(&answer);
        let people = site.send("GET", "/v1/people", &cookie, Value::Null).await;
        assert_eq!(people.status, StatusCode::OK);
    }
}

#[sqlx::test(migrations = false)]
async fn a_person_in_two_workspaces_names_the_workspace(pool: PgPool) {
    let site = Site::new(pool).await;
    site.set_up().await;
    sqlx::raw_sql(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_2', 'other');
         INSERT INTO people (id, workspace_id, key, name) VALUES ('per_2', 'wsp_2', 'noor', 'N');
         INSERT INTO local_accounts (person_id, password_hash, permissions)
            SELECT 'per_2', password_hash, '{people:read}' FROM local_accounts;",
    )
    .execute(&site.pool)
    .await
    .unwrap();
    let answer = site.log_in("", PASSWORD).await;
    assert_eq!(answer.body["code"], "wrong_login");
    let body = json!({ "key": "noor", "password": PASSWORD, "workspace": "other" });
    let answer = site.send("POST", "/v1/session", "", body).await;
    assert_eq!(answer.body["workspace"]["name"], "other");
    assert_eq!(answer.body["permissions"], json!(["people:read"]));

    let cookie = cookies(&answer);
    let people = site.send("GET", "/v1/people", &cookie, Value::Null).await;
    assert_eq!(people.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(people.body["items"][0]["id"], "per_2");
    let body = json!({ "name": "Eva" });
    let answer = site.send("PUT", "/v1/people/eva", &cookie, body).await;
    assert_eq!(answer.body["code"], "missing_permission");
}

#[sqlx::test(migrations = false)]
async fn guessing_a_password_stops_and_does_not_lock_out_a_known_browser(pool: PgPool) {
    let site = Site::new(pool).await;
    let known = cookies(&site.set_up().await);
    site.send("DELETE", "/v1/session", &known, Value::Null)
        .await;

    // At the same time, so that every guess has to count before it is checked.
    let mut guesses = tokio::task::JoinSet::new();
    for _ in 0..13 {
        let router = site.router.clone();
        guesses.spawn(async move {
            let body = json!({ "key": "noor", "password": "wrong horse battery" });
            let answer = send(&router, "POST", "/v1/session", &[SAME_SITE], body).await;
            answer.status
        });
    }
    let statuses = guesses.join_all().await;
    let refused = statuses
        .iter()
        .filter(|status| **status == StatusCode::TOO_MANY_REQUESTS)
        .count();
    assert_eq!(refused, 3);

    let answer = site.log_in("", PASSWORD).await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(answer.body["code"], "too_many_tries");
    let wait: u64 = answer.headers["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=900).contains(&wait));

    assert_eq!(site.log_in(&known, PASSWORD).await.status, StatusCode::OK);
    let made_up = site.log_in("polder-hub-known=polder_1", PASSWORD).await;
    assert_eq!(made_up.status, StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test(migrations = false)]
async fn behind_https_the_cookie_is_secure(pool: PgPool) {
    let site = Site::at(pool, Some("https://test.acme.example")).await;
    let answer = site.set_up().await;
    let cookie = answer.headers["set-cookie"].to_str().unwrap();
    assert!(cookie.starts_with("__Host-polder-hub="));
    assert!(cookie.ends_with("; Secure"));
    let session = site
        .send("GET", "/v1/session", &cookies(&answer), Value::Null)
        .await;
    assert_eq!(session.status, StatusCode::OK);

    // The proxy may send another Host, so the address in the settings counts.
    let login = json!({ "key": "noor", "password": PASSWORD });
    for (origin, status) in [
        ("https://test.acme.example", StatusCode::OK),
        ("http://test.acme.example", StatusCode::FORBIDDEN),
        ("http://10.0.0.1:4100", StatusCode::FORBIDDEN),
    ] {
        let headers = [("host", "10.0.0.1:4100"), ("origin", origin)];
        let answer = send(&site.router, "POST", "/v1/session", &headers, login.clone()).await;
        assert_eq!(answer.status, status, "{origin}");
    }
}

#[sqlx::test(migrations = false)]
async fn passwords_and_sessions_are_only_stored_as_a_hash(pool: PgPool) {
    let site = Site::new(pool).await;
    let cookie = cookies(&site.set_up().await);
    let secret = cookie.split(['=', ';']).nth(1).unwrap();
    let stored: String = sqlx::query_scalar(
        "SELECT (SELECT string_agg(a::text, ' ') FROM local_accounts a)
             || (SELECT string_agg(t::text, ' ') FROM tokens t)
             || (SELECT string_agg(l::text, ' ') FROM audit_log l)",
    )
    .fetch_one(&site.pool)
    .await
    .unwrap();
    assert!(stored.contains("$argon2id$v=19$m=19456,t=2,p=1$"));
    assert!(!stored.contains(PASSWORD) && !stored.contains(secret));
}
