#![allow(clippy::unwrap_used)]

mod common;

use axum::http::StatusCode;
use common::PRODUCT;
use polder_core::{server::Product, sign_in::SignIn};
use polder_testing::{Answer, send};
use serde_json::Value;
use sqlx::postgres::PgConnectOptions;

/// None of these paths needs the database.
async fn request(product: &'static Product, method: &str, path: &str) -> Answer {
    let pool = polder_core::database::pool(PgConnectOptions::new());
    let router = (product.router)(pool, SignIn::new(product, None));
    send(&router, method, path, &[], Value::Null).await
}

#[tokio::test]
async fn paths_of_the_web_app_return_the_page() {
    for path in ["/", "/index.html", "/schedules/payments", "/alerts?open=1"] {
        let answer = request(&PRODUCT, "GET", path).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}");
        assert!(answer.text.contains("<title>Test"), "{path}");
        assert_eq!(answer.headers["content-type"], "text/html; charset=utf-8");
        assert_eq!(answer.headers["cache-control"], "no-cache");
        let policy = answer.headers["content-security-policy"].to_str().unwrap();
        assert!(policy.contains("default-src 'self'"));
        assert!(policy.contains("frame-ancestors 'none'"));
        assert_eq!(answer.headers["x-content-type-options"], "nosniff");
        assert_eq!(answer.headers["referrer-policy"], "same-origin");
    }
}

#[tokio::test]
async fn assets_may_be_kept_forever() {
    let answer = request(&PRODUCT, "GET", "/assets/app-1a2b3c.js").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(
        answer.headers["cache-control"],
        "public, max-age=31536000, immutable"
    );
    assert_eq!(
        answer.headers["content-type"],
        "text/javascript; charset=utf-8"
    );
}

#[tokio::test]
async fn other_unknown_paths_stay_errors() {
    for (method, path, status) in [
        ("GET", "/v1", StatusCode::NOT_FOUND),
        ("GET", "/v1/nothing", StatusCode::NOT_FOUND),
        ("GET", "/mcp/nothing", StatusCode::NOT_FOUND),
        ("GET", "/health/nothing", StatusCode::NOT_FOUND),
        ("GET", "/assets/old.js", StatusCode::NOT_FOUND),
        ("GET", "/../Cargo.toml", StatusCode::NOT_FOUND),
        ("GET", "/../common/mod.rs", StatusCode::NOT_FOUND),
        ("POST", "/schedules", StatusCode::NOT_FOUND),
        ("GET", "/mcp", StatusCode::METHOD_NOT_ALLOWED),
        ("PUT", "/v1/session", StatusCode::METHOD_NOT_ALLOWED),
    ] {
        let answer = request(&PRODUCT, method, path).await;
        assert_eq!(answer.status, status, "{method} {path}");
        assert_eq!(answer.headers["content-type"], "application/problem+json");
        assert_eq!(answer.headers["cache-control"], "no-store");
        assert!(answer.body["fix"].is_string(), "{method} {path}");
    }
}

#[tokio::test]
async fn without_built_screens_the_page_says_what_to_do() {
    const NOT_BUILT: Product = Product {
        web: |_| None,
        ..PRODUCT
    };
    let answer = request(&NOT_BUILT, "GET", "/").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert!(answer.text.contains("just setup"));
}

/// The page at `path`, for a product with this public address.
async fn page(public_url: Option<&str>, path: &str) -> String {
    let pool = polder_core::database::pool(PgConnectOptions::new());
    let sign_in = SignIn::new(&PRODUCT, public_url.map(str::to_owned));
    let router = (PRODUCT.router)(pool, sign_in);
    send(&router, "GET", path, &[], Value::Null).await.text
}

#[tokio::test]
async fn the_page_finds_its_files_and_knows_its_path() {
    for path in ["/", "/index.html", "/alerts/1"] {
        for public_url in [None, Some("https://acme.example")] {
            let text = page(public_url, path).await;
            assert!(text.contains(r#"src="/assets/app-1a2b3c.js""#), "{text}");
            assert!(!text.contains("polder-base"), "{text}");
        }
        let text = page(Some("https://acme.example/on-call"), path).await;
        assert!(
            text.contains(r#"src="/on-call/assets/app-1a2b3c.js""#),
            "{text}"
        );
        let meta = "<head>\n<meta name=\"polder-base\" content=\"/on-call\">";
        assert!(text.contains(meta), "{text}");
    }
}

#[tokio::test]
async fn a_change_from_a_product_with_a_path_compares_only_the_origin() {
    let pool = polder_core::database::pool(PgConnectOptions::new());
    let public_url = Some("https://acme.example/on-call".to_owned());
    let sign_in = SignIn::new(&PRODUCT, public_url);
    assert_eq!(sign_in.base_path(), "/on-call");
    let router = (PRODUCT.router)(pool, sign_in);
    for (origin, is_own) in [
        ("https://acme.example", true),
        ("https://acme.example/on-call", false),
        ("https://evil.example", false),
        ("http://acme.example", false),
    ] {
        let headers = [("origin", origin)];
        let body = serde_json::json!({ "secret": "x" });
        let answer = send(&router, "POST", "/v1/sign-in-links/use", &headers, body).await;
        // Past the check, the database that is not there is what fails.
        assert_eq!(answer.body["code"] != "cross_site", is_own, "{origin}");
    }
}
