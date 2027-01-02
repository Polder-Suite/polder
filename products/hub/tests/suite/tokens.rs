//! Tokens are made in Hub, and the products that they are for copy them.

use std::time::Duration;

use axum::http::StatusCode;
use polder_core::{config::SuiteSecret, hub};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    blocking::token_status,
    product::{DOCS, WORK},
    world::{Browser, SECRET, Server, assert_code},
};

struct World {
    hub: Server,
    work: Server,
    docs: Server,
    noor: Browser,
    eva: Browser,
}

/// Noor is an admin and Eva a member. Both used Work, and neither used Docs.
async fn world(pool: &PgPool) -> World {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let docs = Server::product(pool, &DOCS, 4003, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", "member").await;
    eva.sign_in(&work, &hub).await;
    World {
        hub,
        work,
        docs,
        noor,
        eva,
    }
}

async fn copy(product: &Server, of: &polder_core::server::Product, hub: &Server) {
    let secret = SuiteSecret::new(SECRET).unwrap();
    hub::copy_tokens(&product.pool, of, &hub.address(), &secret)
        .await
        .unwrap();
}

async fn make(browser: &Browser, hub: &Server, body: Value) -> (String, Value) {
    let made = browser.ok(hub, "PUT", "/v1/tokens", body).await;
    let secret = made["secret"].as_str().unwrap().to_owned();
    (secret, made["token"].clone())
}

async fn session(server: &Server, token: &str) -> Value {
    let answer = server.call("GET", "/v1/session", token, Value::Null).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    answer.body
}

async fn works(server: &Server, token: &str) -> bool {
    token_status(server, "/v1/session", token).await == StatusCode::OK
}

async fn revoke(browser: &Browser, hub: &Server, token: &Value) {
    let path = format!("/v1/tokens/{}", token["id"].as_str().unwrap());
    let answer = browser.send(hub, "DELETE", &path, Value::Null).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.body);
}

#[sqlx::test(migrations = false)]
async fn one_token_works_on_the_products_it_is_for_and_no_others(pool: PgPool) {
    let World {
        hub,
        work,
        docs,
        noor,
        ..
    } = world(&pool).await;
    let body = json!({ "name": "Assistant", "kind": "agent", "products": {
        "work": ["items:read", "people:read"], "docs": ["pages:read", "people:read"] } });
    let (secret, token) = make(&noor, &hub, body).await;
    assert_eq!(
        token["products"]["work"],
        json!(["items:read", "people:read"])
    );
    assert_eq!(token["last_used_at"], Value::Null);
    // A product that has not copied it does not know it.
    assert!(!works(&work, &secret).await);
    copy(&work, &WORK, &hub).await;
    copy(&docs, &DOCS, &hub).await;

    // Each gets its own permissions, as far as the product has them.
    assert_eq!(
        session(&work, &secret).await["permissions"],
        json!(["people:read"])
    );
    assert_eq!(session(&docs, &secret).await["person"]["key"], "noor");
    assert!(!works(&hub, &secret).await);
    let only_hub = json!({ "name": "Invites", "kind": "person",
        "products": { "hub": ["people:read"] } });
    let (at_hub, _) = make(&noor, &hub, only_hub).await;
    copy(&work, &WORK, &hub).await;
    assert!(works(&hub, &at_hub).await);
    assert!(!works(&work, &at_hub).await);

    // The secret is in no database, and the hash only where the token works.
    for server in [&hub, &work, &docs] {
        let stored = server
            .text("SELECT string_agg(t::text, ' ') FROM tokens t")
            .await;
        assert!(!stored.contains(&secret));
    }

    // Hub hears when a product used it.
    let used = "SELECT count(last_used_at)::text FROM tokens WHERE from_hub";
    for _ in 0..100 {
        if work.text(used).await == "1" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    copy(&work, &WORK, &hub).await;
    let listed = noor.get(&hub, "/v1/tokens").await;
    let listed = listed["items"].as_array().unwrap();
    let found = listed.iter().find(|t| t["name"] == "Assistant").unwrap();
    assert!(found["last_used_at"].is_string(), "{found}");

    revoke(&noor, &hub, &token).await;
    // Until the next copy, it still works.
    assert!(works(&work, &secret).await);
    copy(&work, &WORK, &hub).await;
    copy(&docs, &DOCS, &hub).await;
    assert!(!works(&work, &secret).await);
    assert!(!works(&docs, &secret).await);
}

#[sqlx::test(migrations = false)]
async fn a_token_works_on_a_product_that_its_person_never_opened(pool: PgPool) {
    let World { hub, docs, eva, .. } = world(&pool).await;
    let body = json!({ "name": "script", "kind": "person",
        "products": { "docs": ["pages:read", "people:read"] } });
    let (secret, _) = make(&eva, &hub, body).await;
    copy(&docs, &DOCS, &hub).await;
    let first = session(&docs, &secret).await;
    assert_eq!(first["person"]["key"], "eva", "{first}");
    assert_eq!(first["role"], "member", "{first}");

    // Signing in later finds the same person.
    let answer = eva.sign_in(&docs, &hub).await;
    assert_eq!(answer.body["session"]["person"]["key"], "eva");
}

#[sqlx::test(migrations = false)]
async fn a_token_of_a_service_is_of_one_workspace_everywhere(pool: PgPool) {
    let World {
        hub,
        work,
        noor,
        eva,
        ..
    } = world(&pool).await;
    for key in ["ops", "web"] {
        let path = format!("/v1/workspaces/{key}");
        noor.ok(&hub, "PUT", &path, json!({ "name": key })).await;
    }
    let path = "/v1/workspaces/ops/members/eva";
    noor.ok(&hub, "PUT", path, json!({ "role": "admin" })).await;
    let service = |name: &str, workspace: Value| {
        json!({ "name": name, "kind": "service", "workspace": workspace,
            "products": { "work": ["people:read"] } })
    };
    let refused = noor
        .send(&hub, "PUT", "/v1/tokens", service("ci", Value::Null))
        .await;
    assert_code(&refused, "workspace_required");
    let (secret, token) = make(&noor, &hub, service("ci", json!("web"))).await;
    assert_eq!(token["workspace"], "web");
    // The admin of a workspace makes and revokes those of theirs, and sees no other.
    let (_, theirs) = make(&eva, &hub, service("ci", Value::Null)).await;
    assert_eq!(theirs["workspace"], "ops");
    let refused = eva
        .send(&hub, "PUT", "/v1/tokens", service("x", json!("web")))
        .await;
    assert_code(&refused, "not_a_workspace_admin");
    let seen = eva.get(&hub, "/v1/tokens").await;
    assert_eq!(seen["items"].as_array().unwrap().len(), 1, "{seen}");
    assert_eq!(seen["service_workspaces"], json!(["ops"]));
    let path = format!("/v1/tokens/{}", token["id"].as_str().unwrap());
    let refused = eva.send(&hub, "DELETE", &path, Value::Null).await;
    assert_code(&refused, "not_found");
    revoke(&eva, &hub, &theirs).await;

    copy(&work, &WORK, &hub).await;
    let seen = work
        .call("GET", "/v1/workspaces", &secret, Value::Null)
        .await;
    let items = seen.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{}", seen.body);
    assert_eq!(items[0]["key"], "web");
}

#[sqlx::test(migrations = false)]
async fn nobody_makes_a_token_with_more_than_they_have(pool: PgPool) {
    let World { hub, noor, eva, .. } = world(&pool).await;
    let body =
        |kind: &str, products: Value| json!({ "name": "x", "kind": kind, "products": products });
    for (kind, products, code) in [
        ("person", json!({}), "invalid_request"),
        (
            "person",
            json!({ "nope": ["people:read"] }),
            "invalid_request",
        ),
        ("person", json!({ "work": [] }), "invalid_request"),
        (
            "person",
            json!({ "work": ["pages:read"] }),
            "invalid_request",
        ),
        (
            "person",
            json!({ "work": ["accounts:write"] }),
            "more_than_you_have",
        ),
        (
            "person",
            json!({ "hub": ["people:write"] }),
            "more_than_you_have",
        ),
        (
            "service",
            json!({ "work": ["items:read"] }),
            "missing_permission",
        ),
    ] {
        let answer = eva
            .send(&hub, "PUT", "/v1/tokens", body(kind, products))
            .await;
        assert_code(&answer, code);
    }
    let listed = noor.get(&hub, "/v1/tokens").await;
    assert_eq!(listed["items"], json!([]));

    // Only a person who is signed in makes one, whatever the token may do.
    let all = json!({ "hub": ["accounts:write"] });
    let (secret, _) = make(&noor, &hub, body("person", all.clone())).await;
    let answer = hub
        .call("PUT", "/v1/tokens", &secret, body("person", all.clone()))
        .await;
    assert_code(&answer, "session_required");
    let again = noor
        .send(&hub, "PUT", "/v1/tokens", body("person", all))
        .await;
    assert_code(&again, "name_taken");
}

#[sqlx::test(migrations = false)]
async fn products_make_no_tokens_and_keep_theirs_without_hub(pool: PgPool) {
    let World {
        mut hub,
        work,
        noor,
        ..
    } = world(&pool).await;
    let answer = noor.send(&work, "GET", "/v1/tokens", Value::Null).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    let body = json!({ "name": "script", "kind": "person",
        "products": { "work": ["people:read"] } });
    let (secret, _) = make(&noor, &hub, body).await;
    copy(&work, &WORK, &hub).await;

    // Only a product of the suite gets the hashes.
    let answer = hub
        .call("GET", "/v1/suite/tokens/work", "wrong", Value::Null)
        .await;
    assert_code(&answer, "wrong_secret");

    let address = hub.address();
    hub.stop().await;
    let suite = SuiteSecret::new(SECRET).unwrap();
    assert!(
        hub::copy_tokens(&work.pool, &WORK, &address, &suite)
            .await
            .is_err()
    );
    assert!(works(&work, &secret).await);
}

#[sqlx::test(migrations = false)]
async fn full_limits_still_take_tokens_away(pool: PgPool) {
    let World {
        hub, work, noor, ..
    } = world(&pool).await;
    let body = |name: &str| json!({ "name": name, "kind": "person", "products": { "work": ["people:read"] } });
    let (first, token) = make(&noor, &hub, body("one")).await;
    copy(&work, &WORK, &hub).await;
    // Both are full with one token.
    polder_testing::limit(&hub.pool, &polder_hub::PRODUCT, "tokens", 1).await;
    polder_testing::limit(&work.pool, &WORK, "tokens", 1).await;
    let refused = noor.send(&hub, "PUT", "/v1/tokens", body("two")).await;
    assert_code(&refused, "limit_reached");

    revoke(&noor, &hub, &token).await;
    let (second, _) = make(&noor, &hub, body("two")).await;
    copy(&work, &WORK, &hub).await;
    assert!(!works(&work, &first).await);
    assert!(works(&work, &second).await);

    // Revoking is not a change that a full day of changes stops.
    polder_testing::limit(&hub.pool, &polder_hub::PRODUCT, "changes", 0).await;
    let listed = noor.get(&hub, "/v1/tokens").await;
    revoke(&noor, &hub, &listed["items"][0]).await;
    let refused = noor.send(&hub, "PUT", "/v1/tokens", body("three")).await;
    assert_code(&refused, "limit_reached");
}

#[sqlx::test(migrations = false)]
async fn a_new_secret_and_name_replace_the_old_ones_everywhere(pool: PgPool) {
    let World {
        hub,
        work,
        noor,
        eva,
        ..
    } = world(&pool).await;
    let body = |name: &str| json!({ "name": name, "kind": "person", "products": { "work": ["people:read"] } });
    let (old, token) = make(&eva, &hub, body("script")).await;
    make(&eva, &hub, body("other")).await;
    copy(&work, &WORK, &hub).await;
    let path = format!("/v1/tokens/{}", token["id"].as_str().unwrap());
    let secret_path = format!("{path}/secret");

    let refused = eva
        .send(&hub, "PATCH", &path, json!({ "name": "other" }))
        .await;
    assert_code(&refused, "name_taken");
    let renamed = eva
        .ok(&hub, "PATCH", &path, json!({ "name": "deploy" }))
        .await;
    assert_eq!(renamed["name"], "deploy");

    // An admin can rename it, but must not get a secret that acts as someone else.
    noor.ok(&hub, "PATCH", &path, json!({ "name": "deploy script" }))
        .await;
    let refused = noor.send(&hub, "PUT", &secret_path, json!({})).await;
    assert_code(&refused, "not_your_token");

    let made = eva
        .ok(&hub, "PUT", &secret_path, json!({ "expires_in_days": 7 }))
        .await;
    let new = made["secret"].as_str().unwrap();
    assert_ne!(new, old);
    assert_eq!(made["token"]["id"], token["id"]);
    assert_ne!(made["token"]["expires_at"], token["expires_at"]);
    copy(&work, &WORK, &hub).await;
    assert!(!works(&work, &old).await);
    assert!(works(&work, new).await);
    assert_eq!(
        work.text("SELECT name FROM tokens WHERE from_hub AND name LIKE 'deploy%'")
            .await,
        "deploy script"
    );

    // A token cannot do either, whatever it may do.
    let all = json!({ "name": "all", "kind": "person",
        "products": { "hub": ["accounts:write"] } });
    let (at_hub, _) = make(&noor, &hub, all).await;
    let answer = hub.call("PUT", &secret_path, &at_hub, json!({})).await;
    assert_code(&answer, "session_required");
    let renaming = json!({ "name": "mine" });
    let answer = hub.call("PATCH", &path, &at_hub, renaming).await;
    assert_code(&answer, "session_required");

    // An expired one comes back only when it fits in the limit.
    hub.sql("UPDATE tokens SET expires_at = now() - interval '1 day' WHERE name = 'deploy script'")
        .await;
    polder_testing::limit(&hub.pool, &polder_hub::PRODUCT, "tokens", 1).await;
    let refused = eva.send(&hub, "PUT", &secret_path, json!({})).await;
    assert_code(&refused, "limit_reached");
}

#[sqlx::test(migrations = false)]
async fn revoked_tokens_are_listed_for_30_days(pool: PgPool) {
    let World { hub, noor, eva, .. } = world(&pool).await;
    let body = json!({ "name": "script", "kind": "person",
        "products": { "work": ["people:read"] } });
    let (_, token) = make(&noor, &hub, body).await;
    revoke(&noor, &hub, &token).await;
    let listed = noor.get(&hub, "/v1/tokens").await;
    assert_eq!(listed["items"], json!([]));
    assert_eq!(listed["revoked"][0]["name"], "script");
    assert_eq!(
        listed["revoked"][0]["products"]["work"],
        json!(["people:read"])
    );
    assert!(listed["revoked"][0]["revoked_at"].is_string(), "{listed}");
    // Nobody sees more of the revoked ones than of the others.
    assert_eq!(eva.get(&hub, "/v1/tokens").await["revoked"], json!([]));
    // It cannot come back.
    let path = format!("/v1/tokens/{}", token["id"].as_str().unwrap());
    let refused = noor
        .send(&hub, "PATCH", &path, json!({ "name": "again" }))
        .await;
    assert_code(&refused, "not_found");
    let refused = noor
        .send(&hub, "PUT", &format!("{path}/secret"), json!({}))
        .await;
    assert_code(&refused, "not_found");

    hub.sql("UPDATE tokens SET revoked_at = now() - interval '31 days' WHERE name = 'script'")
        .await;
    assert_eq!(noor.get(&hub, "/v1/tokens").await["revoked"], json!([]));
}
