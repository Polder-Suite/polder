//! Connecting products, and who may do that.

use polder_testing::send;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::{CATALOG, WORK},
    world::{Browser, LOCAL_PASSWORD, PASSWORD, Server, assert_code, parse, redirect, with},
};

/// Noor runs both.
async fn world(pool: &PgPool) -> (Server, Server, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor-in-hub").await;
    noor.set_up(&work, "noor").await;
    (hub, work, noor)
}

async fn start(browser: &Browser, product: &Server, hub: &Server) -> String {
    let body = json!({ "address": hub.address() });
    let start = browser.ok(product, "PUT", "/v1/hub/connect", body).await;
    redirect(&start).to_owned()
}

#[sqlx::test(migrations = false)]
async fn a_product_with_accounts_connects(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let setup = noor.get(&work, "/v1/setup").await;
    assert_eq!(setup["sign_in_with"], Value::Null);
    noor.connect(&work, &hub).await;

    let session = noor.get(&work, "/v1/session").await;
    assert_eq!(session["person"]["key"], "noor");
    assert_eq!(
        session["sign_in"],
        json!({
            "with": { "name": "Polder Hub", "address": hub.address() },
            "linked": true, "password": "set",
        })
    );
    let settings = noor.get(&work, "/v1/hub").await;
    assert_eq!(settings["connection"]["address"], hub.address());
    assert_ne!(settings["connection"]["confirmed_at"], Value::Null);
    let products = noor.get(&hub, "/v1/products").await;
    let product = &products["items"][0];
    assert_eq!(product["name"], "Test Work");
    assert_eq!(product["address"], work.address());
    assert_eq!(product["approved_by"], "noor-in-hub");
    assert_ne!(product["last_sign_in_at"], Value::Null);

    // Neither side shows or logs the secret, and Hub does not even have it.
    let secret = work.text("SELECT client_secret FROM hub_connection").await;
    assert!(!settings.to_string().contains(&secret));
    let stored = hub
        .text(
            "SELECT (SELECT string_agg(p::text, ' ') FROM products p)
            || (SELECT string_agg(a::text, ' ') FROM audit_log a)",
        )
        .await;
    assert!(!stored.contains(&secret));
}

#[sqlx::test(migrations = false)]
async fn a_new_product_starts_with_hub(pool: PgPool) {
    let hub = Server::hub(&pool).await;
    let catalog = Server::product(&pool, &CATALOG, 4002).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;

    // The setup code comes first, before anything is called.
    let body = json!({ "code": "wrong", "address": hub.address(), "password": LOCAL_PASSWORD });
    let answer = noor.send(&catalog, "POST", "/v1/setup/hub", body).await;
    assert_code(&answer, "wrong_code");

    noor.set_up_with_hub(&catalog, &hub).await;
    let session = noor.get(&catalog, "/v1/session").await;
    assert_eq!(session["person"]["key"], "noor");
    assert_eq!(session["workspace"]["name"], "acme");
    assert_eq!(session["sign_in"]["linked"], true);
    assert_eq!(noor.get(&catalog, "/v1/setup").await["needed"], false);
    // The password for when Hub is down is the one from setup, and not that of Hub.
    let other = Browser::default();
    let answer = other.log_in(&catalog, "noor", PASSWORD).await;
    assert_code(&answer, "wrong_login");
    assert_eq!(
        other.log_in(&catalog, "noor", LOCAL_PASSWORD).await.status,
        200
    );

    let body =
        json!({ "code": catalog.code, "address": hub.address(), "password": LOCAL_PASSWORD });
    let answer = noor.send(&catalog, "POST", "/v1/setup/hub", body).await;
    assert_code(&answer, "already_set_up");
}

#[sqlx::test(migrations = false)]
async fn only_an_administrator_in_a_browser_connects_a_product(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let body = json!({ "address": hub.address() });
    let eva = noor
        .invite(&work, "eva", &["people:read", "accounts:write"])
        .await;
    let answer = eva
        .send(&work, "PUT", "/v1/hub/connect", body.clone())
        .await;
    assert_code(&answer, "more_than_you_have");
    let answer = work.call("PUT", "/v1/hub/connect", "", body.clone()).await;
    assert_code(&answer, "unauthorized");
    let new = json!({ "name": "x", "kind": "person",
        "permissions": ["people:read", "people:write", "accounts:write"] });
    let token = noor.ok(&work, "PUT", "/v1/tokens", new).await;
    let token = token["secret"].as_str().unwrap();
    for (method, path, body) in [
        ("PUT", "/v1/hub/connect", body),
        ("PUT", "/v1/hub/link", Value::Null),
        ("PUT", "/v1/hub/everyone", json!({ "permissions": null })),
    ] {
        let answer = work.call(method, path, token, body).await;
        assert_code(&answer, "session_required");
    }
}

#[sqlx::test(migrations = false)]
async fn only_an_administrator_in_a_browser_approves(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let url = start(&noor, &work, &hub).await;
    // Someone of Hub without rights, also when they may do almost everything.
    for permissions in [
        &["products:use"][..],
        &[
            "products:use",
            "people:read",
            "people:write",
            "accounts:write",
        ],
    ] {
        let key = format!("eva-{}", permissions.len());
        let eva = noor.invite(&hub, &key, permissions).await;
        let answer = eva.at_hub(&hub, &url).await;
        assert_code(&answer, "more_than_you_have");
    }
    let stranger = Browser::default().at_hub(&hub, &url).await;
    assert_code(&stranger, "unauthorized");

    // A token of an administrator, in every way that could approve or remove.
    let new = json!({ "name": "x", "kind": "person",
        "permissions": ["products:use", "people:read", "people:write", "accounts:write"] });
    let token = noor.ok(&hub, "PUT", "/v1/tokens", new).await;
    let token = token["secret"].as_str().unwrap();
    let approval: Value = parse(url.split_once('?').unwrap().1).into();
    let authorize = json!({ "client_id": "x", "redirect_uri": "x", "response_type": "code" });
    for (method, path, body) in [
        ("PUT", "/v1/products/approve", approval.clone()),
        ("DELETE", "/v1/products/prd_1", Value::Null),
        ("PUT", "/v1/oauth/authorize", authorize),
    ] {
        let answer = hub.call(method, path, token, body).await;
        assert_code(&answer, "session_required");
    }
    // Hub has no MCP at all.
    let answer = hub.call("POST", "/mcp", token, json!({})).await;
    assert_eq!(answer.status, 404);

    // Another site cannot approve with the cookie of an administrator, and cannot show
    // the page inside its own.
    let secret = hub.text("SELECT 'polder-hub=x'").await;
    let headers = [
        ("sec-fetch-site", "cross-site"),
        ("cookie", secret.as_str()),
    ];
    let path = "/v1/products/approve";
    let answer = send(&hub.router, "PUT", path, &headers, approval).await;
    assert_code(&answer, "cross_site");
    let page = hub.call("GET", "/connect?name=x", "", Value::Null).await;
    let policy = page.headers["content-security-policy"].to_str().unwrap();
    assert!(policy.contains("frame-ancestors 'none'"));
    assert_eq!(hub.text("SELECT count(*)::text FROM products").await, "0");
}

#[sqlx::test(migrations = false)]
async fn hub_only_sends_a_code_to_the_address_it_showed(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let url = start(&noor, &work, &hub).await;
    for address in [
        "http://127.0.0.1:4001/path",
        "http://127.0.0.1:4001/",
        "http://me@127.0.0.1:4001",
        "javascript:alert(1)",
        "//evil.example",
        "",
    ] {
        let answer = noor.at_hub(&hub, &with(&url, "address", address)).await;
        assert_code(&answer, "invalid_request");
    }
    let own = with(&url, "address", &hub.address());
    assert_code(&noor.at_hub(&hub, &own).await, "invalid_request");
    let plain = with(&url, "address", "http://work.acme.example");
    assert_code(&noor.at_hub(&hub, &plain).await, "not_encrypted");
    let https = with(&url, "address", "https://work.acme.example");
    let answer = noor.at_hub(&hub, &https).await;
    let start = "https://work.acme.example/signed-in?code=polder_";
    assert!(redirect(&answer.body).starts_with(start));
}

#[sqlx::test(migrations = false)]
async fn an_approval_works_once_and_only_for_who_asked(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let url = start(&noor, &work, &hub).await;
    let code = async |url: &str| {
        let answer = noor.at_hub(&hub, url).await;
        let url = redirect(&answer.body).to_owned();
        parse(url.split_once('?').unwrap().1)["code"].clone()
    };
    let verifier = work.text("SELECT verifier FROM sign_in_flows").await;
    let claim = async |code: &Value, verifier: &str, address: &str| {
        let body = json!({ "code": code, "verifier": verifier, "address": address });
        hub.call("POST", "/v1/connect", "", body).await
    };
    // Whoever saw the code in an address has not the verifier. A try uses it up.
    let stolen = code(&url).await;
    let wrong = "polder_0000000000000000000000000000000000000000000";
    assert_code(
        &claim(&stolen, wrong, &work.address()).await,
        "not_connected",
    );
    assert_code(
        &claim(&stolen, &verifier, &work.address()).await,
        "not_connected",
    );
    // Another product cannot use it.
    let other = code(&url).await;
    let answer = claim(&other, &verifier, "http://127.0.0.1:4009").await;
    assert_code(&answer, "not_connected");
    // Too old, or the administrator lost their rights.
    let old = code(&url).await;
    hub.sql("UPDATE approvals SET expires_at = now()").await;
    assert_code(
        &claim(&old, &verifier, &work.address()).await,
        "not_connected",
    );
    let demoted = code(&url).await;
    hub.sql("UPDATE local_accounts SET permissions = '{products:use}'")
        .await;
    assert_code(
        &claim(&demoted, &verifier, &work.address()).await,
        "not_connected",
    );
    hub.sql("UPDATE local_accounts SET permissions = NULL")
        .await;

    let good = code(&url).await;
    let answer = claim(&good, &verifier, &work.address()).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_code(
        &claim(&good, &verifier, &work.address()).await,
        "not_connected",
    );

    let lasts: String = {
        code(&url).await;
        hub.text("SELECT (max(expires_at) <= now() + interval '60 seconds')::text FROM approvals")
            .await
    };
    assert_eq!(lasts, "true");
}

#[sqlx::test(migrations = false)]
async fn only_the_browser_that_started_finishes(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let url = start(&noor, &work, &hub).await;
    let approved = noor.at_hub(&hub, &url).await;
    let back = redirect(&approved.body);
    // An administrator who opens a link that someone else made.
    let other = Browser::default();
    other.log_in(&work, "noor", PASSWORD).await;
    assert_code(&other.back(&work, back).await, "invalid_request");
    // The same browser, after someone else signed in.
    noor.log_out(&work).await;
    let answer = noor.back(&work, back).await;
    assert_code(&answer, "unauthorized");
    let count = "SELECT count(*)::text FROM hub_connection";
    assert_eq!(work.text(count).await, "0");
}

#[sqlx::test(migrations = false)]
async fn a_product_only_calls_an_address_that_is_a_hub(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let connect = async |address: &str| {
        let body = json!({ "address": address });
        noor.send(&work, "PUT", "/v1/hub/connect", body).await
    };
    for address in ["hub", "file:///etc/passwd", "http://127.0.0.1:1/path"] {
        assert_code(&connect(address).await, "invalid_request");
    }
    assert_code(&connect("http://10.0.0.5:4100").await, "not_encrypted");
    assert_code(&connect(&work.address()).await, "invalid_request");

    // Nothing there, a database, and a server that sends us on: one answer for all.
    let elsewhere = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let moved = format!("http://{}", elsewhere.local_addr().unwrap());
    let target = hub.address();
    let router = axum::Router::new().fallback(move |uri: axum::http::Uri| async move {
        axum::response::Redirect::temporary(&format!("{target}{uri}"))
    });
    tokio::spawn(async move { axum::serve(elsewhere, router).await });
    let nothing = connect("http://127.0.0.1:1").await;
    assert_code(&nothing, "hub_unavailable");
    let postgres = std::env::var("DATABASE_URL").unwrap();
    let port = postgres.rsplit(':').next().unwrap();
    let port = port.split('/').next().unwrap();
    let postgres = connect(&format!("http://127.0.0.1:{port}")).await;
    assert_eq!(postgres.body, nothing.body);
    assert_eq!(connect(&moved).await.body, nothing.body);
    // Hub under another name than it calls itself.
    let named = hub.address().replace("127.0.0.1", "localhost");
    let flows = "SELECT count(*)::text FROM sign_in_flows";
    assert_eq!(work.text(flows).await, "0");
    assert_eq!(connect(&named).await.status, 200);
}

#[sqlx::test(migrations = false)]
async fn a_product_keeps_someone_who_gets_in_without_hub(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    noor.invite(&work, "eva", &["people:read"]).await;
    let body = json!({ "address": hub.address() });
    work.sql("UPDATE local_accounts SET password_hash = NULL WHERE permissions IS NULL")
        .await;
    let answer = noor.send(&work, "PUT", "/v1/hub/connect", body).await;
    assert_code(&answer, "nobody_gets_in");
}

#[sqlx::test(migrations = false)]
async fn a_product_is_disconnected_from_either_side(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    noor.connect(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", &["products:use"]).await;
    let products = noor.get(&hub, "/v1/products").await;
    let id = products["items"][0]["id"].as_str().unwrap();
    // Somebody without rights sees where they can go, and no more.
    let seen = eva.get(&hub, "/v1/products").await;
    assert_eq!(seen["items"][0]["name"], "Test Work");
    assert_eq!(seen["items"][0]["last_contact_at"], Value::Null);
    let path = format!("/v1/products/{id}");
    let answer = eva.send(&hub, "DELETE", &path, Value::Null).await;
    assert_code(&answer, "more_than_you_have");

    noor.ok(&hub, "DELETE", &path, Value::Null).await;
    let start = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    let answer = noor.at_hub(&hub, redirect(&start)).await;
    assert_code(&answer, "not_found");
    let secret = work.text("SELECT client_secret FROM hub_connection").await;
    let answer = hub.call("DELETE", "/v1/connect", &secret, json!({})).await;
    assert_code(&answer, "not_connected");

    // Connecting again repairs it, and the product itself can stop too.
    noor.connect(&work, &hub).await;
    noor.ok(&work, "DELETE", "/v1/hub", Value::Null).await;
    let products = "SELECT count(*)::text FROM products WHERE removed_at IS NULL";
    for _ in 0..50 {
        if hub.text(products).await == "0" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(hub.text(products).await, "0");
    let session = noor.get(&work, "/v1/session").await;
    assert_eq!(session["sign_in"]["with"], Value::Null);
}
