//! Hub is down, moved or replaced.

use polder_core::server::make_sign_in_link;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, PASSWORD, Server, assert_code},
};

async fn world(pool: &PgPool) -> (Server, Server, Browser, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.connect(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", &["products:use"]).await;
    let body = json!({ "permissions": ["people:read"] });
    noor.give(&work, "eva", body).await;
    eva.sign_in(&work, &hub).await;
    (hub, work, noor, eva)
}

async fn link(server: &Server, product: &polder_core::server::Product, key: &str) -> String {
    make_sign_in_link(product, &server.pool, &server.address(), key)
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
    let token = token["secret"].as_str().unwrap();
    let answer = work.call("GET", "/v1/people", token, Value::Null).await;
    assert_eq!(answer.status, 200);
    let mut other = new;
    other["name"] = json!("y");
    noor.ok(&work, "PUT", "/v1/tokens", other).await;
    noor.get(&work, "/v1/hub").await;
    noor.ok(&work, "DELETE", "/v1/people/eva/sign-in", Value::Null)
        .await;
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
        let error = make_sign_in_link(&WORK, &work.pool, "", key)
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
async fn in_hub_the_command_gives_a_new_password(pool: PgPool) {
    let hub = Server::hub(&pool).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    let url = link(&hub, &polder_hub::PRODUCT, "noor").await;
    let (page, secret) = url.split_once('#').unwrap();
    assert_eq!(page, format!("{}/set-password", hub.address()));
    let body = json!({ "secret": secret, "password": "another fine password" });
    let other = Browser::default();
    other.ok(&hub, "POST", "/v1/sign-in-links/use", body).await;
    assert!(!noor.is_in(&hub).await);
    let answer = noor.log_in(&hub, "noor", PASSWORD).await;
    assert_code(&answer, "wrong_login");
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

#[sqlx::test(migrations = false)]
async fn another_hub_at_the_same_address_is_not_trusted(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    noor.ok(
        &work,
        "PUT",
        "/v1/hub/everyone",
        json!({ "permissions": ["people:read"] }),
    )
    .await;
    // As if someone started again with an empty database at the same address.
    hub.sql("UPDATE installation SET id = 'hub_other'").await;
    for (method, path, body) in [
        ("POST", "/v1/hub/sign-in", json!({})),
        ("GET", "/v1/hub/people", Value::Null),
    ] {
        let answer = noor.send(&work, method, path, body).await;
        assert_code(&answer, "another_hub");
    }
    // It also hears no secret: the product was not there after its last visit.
    hub.sql("UPDATE products SET last_contact_at = '2020-01-01'")
        .await;
    noor.send(&work, "GET", "/v1/hub/people", Value::Null).await;
    let contact = "SELECT (last_contact_at < now() - interval '1 day')::text FROM products";
    assert_eq!(hub.text(contact).await, "true");

    // With the id of the right one, but without its key.
    let real = work.text("SELECT hub_id FROM hub_connection").await;
    sqlx::query("UPDATE installation SET id = $1")
        .bind(real)
        .execute(&hub.pool)
        .await
        .unwrap();
    hub.sql("DELETE FROM signing_keys").await;
    eva.log_out(&work).await;
    assert_code(&eva.sign_in(&work, &hub).await, "hub_unavailable");
    assert!(!eva.is_in(&work).await);

    // An administrator who is in, for example with the command, connects the new one.
    // Everybody else has to be connected again, and does not get in by themselves.
    hub.sql("UPDATE installation SET id = 'hub_other'").await;
    noor.connect(&work, &hub).await;
    let settings = noor.get(&work, "/v1/hub").await;
    assert_eq!(settings["not_linked"], json!(["eva"]));
    assert_eq!(settings["connection"]["everyone_permissions"], Value::Null);
    assert_eq!(eva.sign_in(&work, &hub).await.body["result"], "unknown");
    let same = json!({ "permissions": ["people:read"], "same_as": "eva" });
    noor.give(&work, "eva", same).await;
    let answer = eva.sign_in(&work, &hub).await;
    assert_eq!(answer.body["session"]["person"]["key"], "eva");
}
