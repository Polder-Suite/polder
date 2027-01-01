//! The first account on a Hub where sign-up is closed, and what is kept of a session.

use axum::http::StatusCode;
use polder_core::sign_in::SignIn;
use polder_hub::PRODUCT;
use polder_testing::send;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    fake_github::GitHub,
    site::{SAME_SITE, Site, assert_code, cookies},
};

impl Site {
    async fn count(&self, table: &'static str) -> i64 {
        sqlx::query_scalar(match table {
            "people" => "SELECT count(*) FROM people",
            _ => "SELECT count(*) FROM organisations",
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
        json!({ "needed": true, "sign_up": false, "provider": { "kind": "github", "name": "GitHub" } })
    );

    let answer = site.set_up().await;
    let session = json!({
        "product": "Polder Hub",
        "organisation": { "name": "acme" },
        "person": { "key": "noor", "name": "noor" },
        "permissions": PRODUCT.permissions,
        "role": "admin",
        "theme": null,
        "products": [],
        "return_to": "/",
        "is_new": true,
    });
    assert_eq!(answer.body, session);
    for cookie in answer.headers.get_all("set-cookie") {
        let cookie = cookie.to_str().unwrap();
        assert!(cookie.starts_with("polder-hub="));
        assert!(cookie.contains("; Path=/; "));
        assert!(cookie.ends_with("; HttpOnly; SameSite=Strict"));
    }
    let cookie = cookies(&answer);
    let again = site.send("GET", "/v1/session", &cookie, Value::Null).await;
    assert_eq!(again.body["person"], session["person"]);

    let needed = site.send("GET", "/v1/setup", "", Value::Null).await;
    assert_eq!(
        needed.body,
        json!({ "needed": false, "sign_up": false, "provider": { "kind": "github", "name": "GitHub" } })
    );
    let answer = site.github("eva", site.setup()).await;
    assert_code(&answer, StatusCode::CONFLICT, "already_set_up");
    // After a restart there is no new code.
    assert_eq!(Site::new(site.pool).await.code, "");
}

#[sqlx::test(migrations = false)]
async fn only_one_of_two_setups_at_once_wins(pool: PgPool) {
    let site = Site::new(pool).await;
    // Both start while nobody has an account yet.
    let (a, b) = tokio::join!(
        site.github("noor", site.setup()),
        site.github("eva", site.setup())
    );
    let mut statuses = [a.status, b.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
    assert_eq!(site.count("people").await, 1);
}

#[sqlx::test(migrations = false)]
async fn setup_uses_the_organisation_and_person_that_exist(pool: PgPool) {
    let site = Site::new(pool).await;
    sqlx::raw_sql(
        "INSERT INTO organisations (id, name) VALUES ('org_1', 'acme');
         INSERT INTO people (id, organisation_id, key, name) VALUES ('per_1', 'org_1', 'noor', 'N');",
    )
    .execute(&site.pool)
    .await
    .unwrap();
    let answer = site.set_up().await;
    assert_eq!(answer.body["person"]["name"], "noor");
    assert_eq!(site.count("people").await, 1);
    assert_eq!(site.count("organisations").await, 1);
}

#[sqlx::test(migrations = false)]
async fn a_wrong_setup_code_is_refused(pool: PgPool) {
    let site = Site::new(pool).await;
    let mut wrong = site.setup();
    wrong["setup"]["code"] = json!("0000-0000-0000-0000");
    for _ in 0..10 {
        let answer = site.github("noor", wrong.clone()).await;
        assert_code(&answer, StatusCode::FORBIDDEN, "wrong_code");
    }
    let answer = site.github("noor", wrong).await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(answer.headers.contains_key("retry-after"));

    // Those guesses do not stop the owner, who types the code in their own way.
    let mut right = site.setup();
    right["setup"]["code"] = json!(site.code.to_lowercase().replace('-', " "));
    let answer = site.github("noor", right).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
}

#[sqlx::test(migrations = false)]
async fn setup_explains_mistakes_and_changes_nothing(pool: PgPool) {
    let site = Site::new(pool).await;
    let mut unnamed = site.setup();
    unnamed["setup"]["organisation"] = json!("  ");
    let mut both = site.setup();
    both["invitation"] = json!("polder_00");
    for body in [unnamed, both] {
        let answer = site.github("noor", body).await;
        assert_code(&answer, StatusCode::BAD_REQUEST, "invalid_request");
    }
    // Without the code, GitHub alone does not make the first account.
    let answer = site.github("noor", json!({})).await;
    assert_code(&answer, StatusCode::FORBIDDEN, "sign_up_closed");
    assert_eq!(site.count("organisations").await, 0);
    site.set_up().await;
}

#[sqlx::test(migrations = false)]
async fn before_the_tables_exist_the_server_is_not_ready(pool: PgPool) {
    let sign_in = SignIn::new(&PRODUCT, None);
    sign_in.use_github(GitHub::start().await.1);
    let router = (PRODUCT.router)(pool, sign_in);
    let setup = json!({ "setup": { "code": "x", "organisation": "acme" } });
    let finish = json!({ "state": "x", "code": "x" });
    for (method, path, body) in [
        ("GET", "/v1/setup", Value::Null),
        ("POST", "/v1/login/start", setup),
        ("POST", "/v1/login/finish", finish),
    ] {
        let answer = send(&router, method, path, &[SAME_SITE], body).await;
        assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert_eq!(answer.headers["content-type"], "application/problem+json");
        assert_eq!(answer.body["code"], "not_ready");
    }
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
    for (origin, status) in [
        ("https://test.acme.example", StatusCode::OK),
        ("http://test.acme.example", StatusCode::FORBIDDEN),
        ("http://10.0.0.1:4100", StatusCode::FORBIDDEN),
    ] {
        let headers = [("host", "10.0.0.1:4100"), ("origin", origin)];
        let path = "/v1/login/start";
        let answer = send(&site.router, "POST", path, &headers, json!({})).await;
        assert_eq!(answer.status, status, "{origin}");
    }
}

#[sqlx::test(migrations = false)]
async fn sessions_are_only_stored_as_a_hash(pool: PgPool) {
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
    assert!(!stored.contains(secret));
}

#[sqlx::test(migrations = false)]
async fn there_are_no_password_endpoints(pool: PgPool) {
    let site = Site::new(pool).await;
    let cookie = cookies(&site.set_up().await);
    for (method, path) in [
        ("POST", "/v1/setup"),
        ("POST", "/v1/sign-up"),
        ("POST", "/v1/session"),
        ("PUT", "/v1/session/password"),
        ("POST", "/v1/sign-in-links/use"),
    ] {
        let answer = site.send(method, path, &cookie, json!({})).await;
        assert!(
            matches!(
                answer.status,
                StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED
            ),
            "{path} {}",
            answer.status
        );
    }
}
