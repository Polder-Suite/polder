#![allow(clippy::unwrap_used)]

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use polder_core::sign_in::SignIn;
use serde_json::{Value, json};
use sqlx::postgres::PgConnectOptions;
use tower::ServiceExt;

async fn get_health(options: PgConnectOptions) -> (StatusCode, Value) {
    let app = polder_on_call::router(
        polder_core::database::pool(options),
        SignIn::new(&polder_on_call::PRODUCT, None),
    );
    let request = Request::get("/health").body(Body::empty()).unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1024).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn is_ok_when_postgres_answers() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL is not set, run `just setup`");
    let (status, body) = get_health(url.parse().unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "status": "ok" }));
}

#[tokio::test]
async fn is_unavailable_when_postgres_is_down() {
    // Bind and drop a listener to find a port nothing listens on.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .unwrap()
        .port();
    let options = PgConnectOptions::new().host("127.0.0.1").port(port);
    let (status, body) = get_health(options).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body, json!({ "status": "unavailable" }));
}
