//! Signing up and in with an OpenID Connect provider, with one of our own.

use axum::http::StatusCode;
use polder_core::server::make_sign_in_link;
use polder_testing::Answer;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    fake_oidc::Oidc,
    world::{Browser, Server, assert_code},
};

async fn hub(pool: &PgPool) -> (Server, Oidc) {
    let mut hub = Server::open_hub(pool).await;
    let (oidc, app) = Oidc::start().await;
    hub.use_oidc(app).await;
    (hub, oidc)
}

async fn go(
    browser: &Browser,
    hub: &Server,
    oidc: &Oidc,
    subject: &str,
    login: &str,
    start: Value,
) -> Answer {
    let start = browser.send(hub, "POST", "/v1/login/start", start).await;
    if !start.status.is_success() {
        return start;
    }
    let back = oidc.approve(&start.body, subject, login);
    browser.send(hub, "POST", "/v1/login/finish", back).await
}

#[sqlx::test(migrations = false)]
async fn someone_signs_up_and_comes_back_by_subject(pool: PgPool) {
    let (hub, oidc) = hub(&pool).await;
    let noor = Browser::default();
    let setup = noor.get(&hub, "/v1/setup").await;
    assert_eq!(
        setup["provider"],
        json!({ "kind": "oidc", "name": "Acme login" })
    );

    let answer = go(&noor, &hub, &oidc, "u-1", "noor@acme.example", json!({})).await;
    let needed = answer.body["organisation_needed"].clone();
    let answer = noor.name_organisation(&hub, &needed, "acme").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["person"]["key"], "noor");

    let again = Browser::default();
    let answer = go(&again, &hub, &oidc, "u-1", "renamed", json!({})).await;
    assert_eq!(answer.body["person"]["key"], "noor", "{}", answer.body);

    // Another subject with the same login is someone else.
    let other = Browser::default();
    let answer = go(&other, &hub, &oidc, "u-2", "noor@acme.example", json!({})).await;
    assert!(
        !answer.body["organisation_needed"].is_null(),
        "{}",
        answer.body
    );
}

#[sqlx::test(migrations = false)]
async fn an_id_token_for_another_request_is_refused(pool: PgPool) {
    let (hub, oidc) = hub(&pool).await;
    oidc.answer_with_wrong_nonce();
    let noor = Browser::default();
    let answer = go(&noor, &hub, &oidc, "u-1", "noor", json!({})).await;
    assert_code(&answer, "provider_unavailable");
    assert!(!noor.is_in(&hub).await);
}

#[sqlx::test(migrations = false)]
async fn a_code_the_provider_does_not_know_is_refused(pool: PgPool) {
    let (hub, oidc) = hub(&pool).await;
    let noor = Browser::default();
    let start = noor.ok(&hub, "POST", "/v1/login/start", json!({})).await;
    let mut back = oidc.approve(&start, "u-1", "noor");
    back["code"] = json!("made-up");
    let answer = noor.send(&hub, "POST", "/v1/login/finish", back).await;
    assert_code(&answer, "provider_refused");
}

/// A Hub that had GitHub and now has another provider.
#[sqlx::test(migrations = false)]
async fn after_a_change_of_provider_a_link_lets_someone_back_in(pool: PgPool) {
    let mut hub = Server::open_hub(&pool).await;
    let noor = Browser::default();
    noor.sign_up(&hub, "noor").await;
    let (oidc, app) = Oidc::start().await;
    let issuer = app.issuer.clone();
    hub.use_oidc(app).await;

    let product = &polder_hub::PRODUCT;
    let address = hub.address();
    let url = make_sign_in_link(product, &hub.pool, &address, Some(&issuer), "noor", None)
        .await
        .unwrap();
    let (_, secret) = url.split_once('#').unwrap();
    let browser = Browser::default();
    let start = json!({ "invitation": secret });
    let answer = go(&browser, &hub, &oidc, "u-1", "noor", start).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["person"]["key"], "noor");
    assert_eq!(answer.body["organisation"]["name"], "noor");

    let later = Browser::default();
    let answer = go(&later, &hub, &oidc, "u-1", "noor", json!({})).await;
    assert_eq!(answer.body["person"]["key"], "noor", "{}", answer.body);
}
