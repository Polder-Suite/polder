//! Everything behind a proxy with https, in containers that restart.

use polder_testing::send;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, Server, assert_code, parse, redirect, with},
};

const WORK_URL: &str = "https://work.acme.example";

#[sqlx::test(migrations = false)]
async fn every_address_follows_public_url(pool: PgPool) {
    let hub = Server::hub_behind_proxy(&pool).await;
    let work = Server::product_behind_proxy(&pool, &WORK, WORK_URL, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;

    let found = hub
        .call("GET", "/.well-known/openid-configuration", "", Value::Null)
        .await;
    assert_eq!(found.body["issuer"], hub.address());
    let token = format!("{}/v1/oauth/token", hub.address());
    assert_eq!(found.body["token_endpoint"], token);

    // The whole way: `connect` checks that each step goes to the public addresses.
    noor.connect(&work, &hub).await;
    let start = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    let url = redirect(&start);
    assert!(url.starts_with(&format!("{}/authorize?", hub.address())));
    let asked = parse(url.split_once('?').unwrap().1);
    assert_eq!(asked["redirect_uri"], format!("{WORK_URL}/signed-in"));
    // The address inside is not where a code may go.
    let inside = with(url, "redirect_uri", "http://0.0.0.0:4100/signed-in");
    assert_code(&noor.at_hub(&hub, &inside).await, "invalid_request");

    let answer = noor.sign_in(&work, &hub).await;
    for cookie in answer.headers.get_all("set-cookie") {
        let cookie = cookie.to_str().unwrap();
        assert!(cookie.starts_with("__Host-test-work"), "{cookie}");
        assert!(cookie.ends_with("; HttpOnly; SameSite=Strict; Secure"));
    }
}

#[sqlx::test(migrations = false)]
async fn a_header_from_outside_changes_nothing(pool: PgPool) {
    let hub = Server::hub_behind_proxy(&pool).await;
    let headers = [
        ("host", "evil.example"),
        ("x-forwarded-host", "evil.example"),
        ("x-forwarded-proto", "https"),
        ("forwarded", "host=evil.example;proto=https"),
    ];
    let path = "/.well-known/openid-configuration";
    let answer = send(&hub.router, "GET", path, &headers, Value::Null).await;
    assert!(!answer.text.contains("evil"));
    // Nor without PUBLIC_URL, where only the Host counts.
    let plain = Server::product(&pool, &WORK, 4001, &hub).await;
    let headers = [
        ("host", "127.0.0.1:4001"),
        ("x-forwarded-host", "evil.example"),
        ("origin", "http://evil.example"),
    ];
    let path = "/v1/hub/sign-in";
    let answer = send(&plain.router, "POST", path, &headers, json!({})).await;
    assert_code(&answer, "cross_site");
}

#[sqlx::test(migrations = false)]
async fn hub_must_call_itself_what_the_product_calls_it(pool: PgPool) {
    let hub = Server::hub_behind_proxy(&pool).await;
    let mut work = Server::product(&pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.connect(&work, &hub).await;
    // The same server under a name that is not its PUBLIC_URL.
    let named = hub.address().replace("127.0.0.1", "localhost");
    work.use_hub_at(&WORK, &named).await;
    let answer = noor.send(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    assert_code(&answer, "hub_unavailable");
}

/// Everything that a step needs later is in the database.
#[sqlx::test(migrations = false)]
async fn a_restart_in_the_middle_changes_nothing(pool: PgPool) {
    let mut hub = Server::hub(&pool).await;
    let mut work = Server::product(&pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;

    let start = noor.ok(&work, "POST", "/v1/hub/connect", json!({})).await;
    work.restart(&WORK).await;
    let approved = noor.at_hub(&hub, redirect(&start)).await;
    hub.restart(&polder_hub::PRODUCT).await;
    let connected = noor.back(&work, redirect(&approved.body)).await;
    assert_eq!(connected.body["result"], "connected", "{}", connected.body);
    let start = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    let at_hub = noor.at_hub(&hub, redirect(&start)).await;
    hub.restart(&polder_hub::PRODUCT).await;
    work.restart(&WORK).await;
    let answer = noor.back(&work, redirect(&at_hub.body)).await;
    assert_eq!(answer.body["result"], "signed_in", "{}", answer.body);

    let before = hub.call("GET", "/v1/oauth/keys", "", Value::Null).await;
    hub.restart(&polder_hub::PRODUCT).await;
    let after = hub.call("GET", "/v1/oauth/keys", "", Value::Null).await;
    assert_eq!(after.body, before.body);
}
