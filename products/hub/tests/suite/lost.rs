//! Hub is down, moved or replaced.

use axum::http::StatusCode;
use polder_core::{auth::ActorKind, server::make_sign_in_link};
use polder_testing::token;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, Server, assert_code},
};

async fn world(pool: &PgPool) -> (Server, Server, Browser, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", "member").await;
    eva.sign_in(&work, &hub).await;
    (hub, work, noor, eva)
}

async fn link(server: &Server, product: &polder_core::server::Product, key: &str) -> String {
    make_sign_in_link(
        product,
        &server.pool,
        &server.address(),
        Some("github"),
        key,
        None,
    )
    .await
    .unwrap()
}

#[sqlx::test(migrations = false)]
async fn everything_but_signing_in_works_without_hub(pool: PgPool) {
    let (mut hub, work, noor, _) = world(&pool).await;
    let new = json!({ "name": "x", "kind": "agent", "permissions": ["people:read"] });
    let token = noor.ok(&work, "PUT", "/v1/tokens", new.clone()).await;
    hub.stop().await;

    assert!(noor.is_in(&work).await);
    let health = work.call("GET", "/health", "", Value::Null).await;
    assert_eq!(health.status, 200, "{}", health.body);
    let token = token["secret"].as_str().unwrap();
    let answer = work.call("GET", "/v1/people", token, Value::Null).await;
    assert_eq!(answer.status, 200);
    let mut other = new;
    other["name"] = json!("y");
    noor.ok(&work, "PUT", "/v1/tokens", other).await;
    noor.get(&work, "/v1/hub").await;
    for (method, path, body) in [
        ("POST", "/v1/hub/sign-in", json!({})),
        ("GET", "/v1/hub/people", Value::Null),
    ] {
        let answer = noor.send(&work, method, path, body).await;
        assert_code(&answer, "hub_unavailable");
    }
}

#[sqlx::test(migrations = false)]
async fn whoever_runs_the_server_gets_in_without_hub(pool: PgPool) {
    let (mut hub, work, _, _) = world(&pool).await;
    hub.stop().await;
    for key in ["eva", "ghost"] {
        let error = make_sign_in_link(&WORK, &work.pool, "", None, key, None)
            .await
            .unwrap_err();
        let error = error.to_string();
        assert!(error.contains("Use one of these: noor"), "{error}");
    }
    let replaced = link(&work, &WORK, "noor").await;
    let url = link(&work, &WORK, "noor").await;
    let (page, secret) = url.split_once('#').unwrap();
    assert_eq!(page, format!("{}/sign-in-link", work.address()));
    let browser = Browser::default();
    let use_it = async |secret: &str| {
        let body = json!({ "secret": secret });
        browser
            .send(&work, "POST", "/v1/sign-in-links/use", body)
            .await
    };
    let old = replaced.split_once('#').unwrap().1;
    assert_code(&use_it(old).await, "not_found");
    let answer = use_it(secret).await;
    assert_eq!(answer.body["person"]["key"], "noor", "{}", answer.body);
    assert!(browser.is_in(&work).await);
    assert_code(&use_it(secret).await, "not_found");

    let late = link(&work, &WORK, "noor").await;
    let minutes = "SELECT (expires_at <= now() + interval '10 minutes')::text FROM sign_in_links";
    assert_eq!(work.text(minutes).await, "true");
    work.sql("UPDATE sign_in_links SET expires_at = now()")
        .await;
    let late = late.split_once('#').unwrap().1;
    assert_code(&use_it(late).await, "not_found");
    // Someone who lost their permissions after it was made.
    let demoted = link(&work, &WORK, "noor").await;
    work.sql("UPDATE local_accounts SET permissions = '{people:read}'")
        .await;
    let demoted = demoted.split_once('#').unwrap().1;
    assert_code(&use_it(demoted).await, "not_found");

    let log = work
        .text(
            "SELECT string_agg(concat_ws(' ', actor_kind, action, target), ', ' ORDER BY id)
             FROM audit_log WHERE action LIKE 'sign_in_link.%'",
        )
        .await;
    let made = "server sign_in_link.made noor";
    let used = "person sign_in_link.used noor";
    assert_eq!(log, [made, made, used, made, made].join(", "));
    let stored = "SELECT string_agg(l::text, ' ') FROM sign_in_links l";
    assert!(!work.text(stored).await.contains(demoted));
    // Guessing stops.
    let mut last = use_it("polder_guess").await;
    for _ in 0..10 {
        last = use_it("polder_guess").await;
    }
    assert_code(&last, "too_many_tries");
}

#[sqlx::test(migrations = false)]
async fn whoever_runs_hub_lets_an_administrator_without_github_back_in(pool: PgPool) {
    let hub = Server::hub(&pool).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    let product = &polder_hub::PRODUCT;
    let make = async |organisation| {
        let (address, provider) = (hub.address(), Some("github"));
        make_sign_in_link(product, &hub.pool, &address, provider, "noor", organisation).await
    };
    // Not for an account that can log in: that would hand it to someone else.
    let error = make(None).await.unwrap_err().to_string();
    assert!(
        error.contains("without an account at the sign-in provider"),
        "{error}"
    );

    // As after the update that removed passwords.
    hub.sql("DELETE FROM linked_accounts").await;
    assert!(make(Some("other")).await.is_err());
    let url = make(None).await.unwrap();
    let (page, secret) = url.split_once('#').unwrap();
    assert_eq!(page, format!("{}/invitation", hub.address()));
    let answer = Browser::default().join(&hub, secret, "noor").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["person"]["key"], "noor");
    assert_eq!(answer.body["organisation"]["name"], "acme");
    assert_eq!(
        answer.body["permissions"],
        json!(polder_hub::PRODUCT.permissions)
    );
}

#[sqlx::test(migrations = false)]
async fn an_administrator_who_lost_their_github_account_uses_a_token(pool: PgPool) {
    let hub = Server::hub(&pool).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    // Noor lost the GitHub account. Whoever runs the server makes a token for Noor, and
    // invites Noor as a new person with it.
    let organisation = hub.text("SELECT id FROM organisations").await;
    let token = token(
        &hub.pool,
        &organisation,
        ActorKind::Person,
        Some("noor"),
        polder_hub::PRODUCT.permissions,
    )
    .await;
    let body = json!({ "name": "Noor" });
    let answer = hub.call("PUT", "/v1/people/noor-2", &token, body).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    let path = "/v1/people/noor-2/sign-in-link";
    let body = json!({ "role": "admin" });
    let link = hub.call("PUT", path, &token, body).await;
    let secret = link.body["secret"].as_str().unwrap();
    let other = Browser::default();
    let answer = other.join(&hub, secret, "noor-new").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["person"]["key"], "noor-2");
    assert_eq!(
        answer.body["permissions"],
        json!(polder_hub::PRODUCT.permissions)
    );
}

#[sqlx::test(migrations = false)]
async fn everybody_keeps_their_account_when_hub_gets_another_address(pool: PgPool) {
    let (mut hub, mut work, noor, eva) = world(&pool).await;
    let before = work
        .text("SELECT string_agg(l::text, ' ') FROM linked_people l")
        .await;
    let old = hub.address();
    hub.move_hub().await;
    assert_ne!(hub.address(), old);
    // Until the product knows the new address, it does not follow it.
    let answer = eva.send(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    assert_code(&answer, "hub_unavailable");
    work.use_hub_at(&WORK, &hub.address()).await;
    for (browser, key) in [(&noor, "noor"), (&eva, "eva")] {
        browser.log_out(&work).await;
        let answer = browser.sign_in(&work, &hub).await;
        assert_eq!(answer.body["session"]["person"]["key"], key);
    }
    noor.get(&work, "/v1/hub/people").await;
    let after = work
        .text("SELECT string_agg(l::text, ' ') FROM linked_people l")
        .await;
    assert_eq!(after, before);
}
