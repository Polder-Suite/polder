//! What a session can do, and when it ends.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/site.rs"]
mod site;

use axum::http::StatusCode;
use common::PRODUCT;
use polder_core::{auth::ActorKind, sign_in::SignIn};
use polder_testing::send;
use serde_json::{Value, json};
use site::{SAME_SITE, Site};
use sqlx::PgPool;

#[sqlx::test(migrations = false)]
async fn before_the_tables_exist_the_server_is_not_ready(pool: PgPool) {
    let router = (PRODUCT.router)(pool, SignIn::new(&PRODUCT, None));
    let headers = [SAME_SITE, ("cookie", "polder-test=x")];
    for path in ["/v1/hub/state", "/v1/session"] {
        let answer = send(&router, "GET", path, &headers, Value::Null).await;
        assert_eq!(answer.status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert_eq!(answer.headers["content-type"], "application/problem+json");
        assert_eq!(answer.body["code"], "not_ready");
    }
}

/// Only Hub has these.
#[sqlx::test(migrations = false)]
async fn a_product_has_no_passwords_setup_or_invitations(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    for (method, path) in [
        ("GET", "/v1/setup"),
        ("POST", "/v1/setup"),
        ("POST", "/v1/session"),
        ("PUT", "/v1/session/password"),
        ("PUT", "/v1/people/eva/sign-in-link"),
        ("POST", "/v1/sign-in-links/look-up"),
    ] {
        let answer = site.send(method, path, &noor, json!({})).await;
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

#[sqlx::test(migrations = false)]
async fn a_session_ends_by_itself_and_by_signing_out(pool: PgPool) {
    let (site, first) = Site::with_people(pool).await;
    let second = site.sign_in("per_noor").await;
    let status = async |cookie: &str| {
        let answer = site.send("GET", "/v1/session", cookie, Value::Null).await;
        answer.status
    };

    let answer = site
        .send("DELETE", "/v1/session", &first, Value::Null)
        .await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    let cleared = answer.headers["set-cookie"].to_str().unwrap();
    assert!(cleared.starts_with("polder-test=; Path=/; Max-Age=0;"));
    assert_eq!(status(&first).await, StatusCode::UNAUTHORIZED);
    assert_eq!(status(&second).await, StatusCode::OK);

    let lasts_30_days: bool = sqlx::query_scalar(
        "SELECT expires_at BETWEEN now() + interval '29 days' AND now() + interval '30 days'
         FROM tokens WHERE revoked_at IS NULL",
    )
    .fetch_one(&site.pool)
    .await
    .unwrap();
    assert!(lasts_30_days);
    sqlx::query("UPDATE tokens SET expires_at = now() - interval '1 second'")
        .execute(&site.pool)
        .await
        .unwrap();
    assert_eq!(status(&second).await, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = false)]
async fn only_our_own_pages_can_make_changes_with_the_cookie(pool: PgPool) {
    let (site, cookie) = Site::with_people(pool).await;
    let cookie = ("cookie", cookie.as_str());
    let host = ("host", "polder.test:4100");
    let put = async |headers: &[(&str, &str)]| {
        let body = json!({ "name": "Eva" });
        send(&site.router, "PUT", "/v1/people/eva", headers, body).await
    };
    for headers in [
        vec![cookie],
        vec![cookie, ("sec-fetch-site", "cross-site")],
        vec![cookie, ("sec-fetch-site", "same-site")],
        vec![cookie, host, ("origin", "https://evil.example")],
        // Another port is another origin, also when the cookie is sent there.
        vec![cookie, host, ("origin", "http://polder.test:4101")],
        vec![cookie, host, ("origin", "null")],
        vec![cookie, ("origin", "null")],
    ] {
        let answer = put(&headers).await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN, "{headers:?}");
        assert_eq!(answer.body["code"], "cross_site");
    }
    let answer = put(&[cookie, host, ("origin", "http://polder.test:4100")]).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
}

#[sqlx::test(migrations = false)]
async fn tokens_and_sessions_do_not_mix(pool: PgPool) {
    let (site, cookie) = Site::with_people(pool).await;
    let secret = cookie.split(['=', ';']).nth(1).unwrap();
    let service = site.token(ActorKind::Service, None, &[]).await;
    let bearer = |token: &str| format!("Bearer {token}");

    // MCP takes no cookie.
    let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
    let answer = site.send("POST", "/mcp", &cookie, ping.clone()).await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
    let as_token = bearer(secret);
    let headers = [("authorization", as_token.as_str())];
    let answer = send(&site.router, "POST", "/mcp", &headers, ping).await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);

    // A token in the cookie does nothing.
    let planted = format!("polder-test={service}");
    let answer = site.send("GET", "/v1/session", &planted, Value::Null).await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);

    // The header wins, also when it is wrong, and needs no same origin.
    let as_token = bearer(&service);
    let headers = [("cookie", cookie.as_str()), ("authorization", &as_token)];
    let answer = send(&site.router, "GET", "/v1/session", &headers, Value::Null).await;
    assert_eq!(answer.body["person"], Value::Null);
    assert_eq!(answer.body["permissions"], json!([]));
    let answer = send(&site.router, "DELETE", "/v1/session", &headers, Value::Null).await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST);
    let headers = [("cookie", cookie.as_str()), ("authorization", "Bearer x")];
    let answer = send(&site.router, "GET", "/v1/session", &headers, Value::Null).await;
    assert_eq!(answer.status, StatusCode::UNAUTHORIZED);
}
