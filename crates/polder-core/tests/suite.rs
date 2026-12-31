//! The other products in `GET /v1/session`.

#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_core::{auth::ActorKind, server::Product, sign_in::SignIn, suite};
use polder_testing::{send, token};
use serde_json::{Value, json};
use sqlx::PgPool;

mod common;

const ON_CALL: Product = Product {
    command: "polder-on-call",
    ..common::PRODUCT
};

#[sqlx::test(migrations = false)]
async fn only_someone_signed_in_sees_the_products(pool: PgPool) {
    polder_core::database::migrate(&pool, (ON_CALL.migrations)())
        .await
        .unwrap();
    sqlx::query("INSERT INTO workspaces (id, name) VALUES ('wsp_1', 'acme')")
        .execute(&pool)
        .await
        .unwrap();
    let token = token(&pool, "wsp_1", ActorKind::Service, None, &[]).await;
    let products = suite::from_lookup(ON_CALL.command, |name| match name {
        "CATALOG_URL" => Some("https://catalog.acme.example".to_owned()),
        "HUB_URL" => Some("https://hub.acme.example".to_owned()),
        _ => None,
    })
    .unwrap();
    let sign_in = SignIn::with_products(&ON_CALL, None, products);
    let router = (ON_CALL.router)(pool, sign_in);

    for path in ["/v1/session", "/v1/hub/state"] {
        let answer = send(&router, "GET", path, &[], Value::Null).await;
        assert!(!answer.text.contains("catalog"), "{path}");
    }
    let bearer = format!("Bearer {token}");
    let headers = [("authorization", bearer.as_str())];
    let answer = send(&router, "GET", "/v1/session", &headers, Value::Null).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(
        answer.body["products"],
        json!([
            {
                "key": "on-call",
                "name": "On-call",
                "description": "Alerts, incidents and who is on call",
                "url": null,
            },
            {
                "key": "catalog",
                "name": "Catalog",
                "description": "What you run and who owns it",
                "url": "https://catalog.acme.example",
            },
            {
                "key": "hub",
                "name": "Polder Hub",
                "description": "Your account and the people",
                "url": "https://hub.acme.example",
            },
        ])
    );
}
