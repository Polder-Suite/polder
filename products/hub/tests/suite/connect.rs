//! Connecting products, and who may do that.

use polder_testing::send;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::{CATALOG, WORK},
    world::{Browser, PASSWORD, Server, assert_code, parse, redirect, with},
};

/// Noor has all permissions in Hub. Work is new.
async fn world(pool: &PgPool) -> (Server, Server, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    (hub, work, noor)
}

async fn start(browser: &Browser, product: &Server) -> String {
    let start = browser
        .ok(product, "POST", "/v1/hub/connect", json!({}))
        .await;
    redirect(&start).to_owned()
}

async fn state(product: &Server) -> Value {
    let answer = product.call("GET", "/v1/hub/state", "", Value::Null).await;
    answer.body["state"].clone()
}

#[sqlx::test(migrations = false)]
async fn a_new_product_belongs_to_who_approves_it(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let shown = noor.get(&work, "/v1/hub/state").await;
    let expected =
        json!({ "hub": { "name": "Polder Hub", "address": hub.address() }, "state": "new" });
    assert_eq!(shown, expected);
    // Nobody can sign in before that.
    let answer = noor.send(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    assert_code(&answer, "not_connected");

    let connected = noor.connect(&work, &hub).await;
    assert_eq!(connected["session"]["person"]["key"], "noor");
    assert_eq!(connected["session"]["workspace"]["name"], "acme");
    assert_eq!(connected["session"]["permissions"], json!(WORK.permissions));
    assert!(noor.is_in(&work).await);
    assert_eq!(state(&work).await, "connected");
    let settings = noor.get(&work, "/v1/hub").await;
    assert_eq!(settings["hub"]["address"], hub.address());
    assert_eq!(settings["not_linked"], json!([]));

    let products = noor.get(&hub, "/v1/products").await;
    let product = &products["items"][0];
    assert_eq!(product["name"], "Test Work");
    assert_eq!(product["address"], work.address());
    assert_eq!(product["approved_by"], "noor");
    let visitors = noor.get(&hub, "/v1/products/people").await;
    assert_eq!(visitors["items"][0]["key"], "noor");
    assert_eq!(
        visitors["items"][0]["products"][0]["name"], "Test Work",
        "{visitors}"
    );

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
async fn a_product_that_is_connected_is_not_new_anymore(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let tom = noor.invite(&hub, "tom", &["all"]).await;
    // Both have all permissions in Hub, and start at the same time.
    let mine = start(&noor, &work).await;
    let his = start(&tom, &work).await;
    let mine = noor.at_hub(&hub, &mine).await;
    let his = tom.at_hub(&hub, &his).await;
    let (a, b) = tokio::join!(
        noor.back(&work, redirect(&mine.body)),
        tom.back(&work, redirect(&his.body))
    );
    let results = [&a.body["result"], &b.body["result"]];
    assert_eq!(
        results.iter().filter(|r| **r == "connected").count(),
        1,
        "{results:?}"
    );
    assert_eq!(
        work.text("SELECT count(*)::text FROM local_accounts").await,
        "1"
    );
    // From now on this needs someone with all permissions here.
    let body = json!({});
    let stranger = Browser::default();
    let answer = stranger.send(&work, "POST", "/v1/hub/connect", body).await;
    assert_code(&answer, "unauthorized");
}

#[sqlx::test(migrations = false)]
async fn a_new_product_keeps_the_people_from_the_command_line(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    work.sql(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_1', 'scripts');
         INSERT INTO people (id, workspace_id, key, name) VALUES ('per_1', 'wsp_1', 'noor', 'N');",
    )
    .await;
    let connected = noor.connect(&work, &hub).await;
    // The same key can be somebody else, so nobody becomes that person silently.
    assert_eq!(connected["session"]["person"]["key"], "noor-2");
    assert_eq!(connected["session"]["workspace"]["name"], "scripts");
}

#[sqlx::test(migrations = false)]
async fn a_product_with_accounts_needs_its_own_administrator(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    work.old_accounts().await;
    assert_eq!(state(&work).await, "has_accounts");
    let connect = async |browser: &Browser, body: Value| {
        browser.send(&work, "POST", "/v1/hub/connect", body).await
    };
    let login = |key: &str, password: &str| json!({ "key": key, "password": password });
    assert_code(&connect(&noor, json!({})).await, "unauthorized");
    let answer = connect(&noor, login("noor", "a wrong password")).await;
    assert_code(&answer, "wrong_login");
    let answer = connect(&noor, login("eva", PASSWORD)).await;
    assert_code(&answer, "more_than_you_have");
    let eva = Browser::with_session(&work, &WORK, "per_2").await;
    assert_code(&connect(&eva, json!({})).await, "more_than_you_have");
    // Too many guesses, with the count of everywhere else.
    let other = Browser::default();
    for _ in 0..10 {
        connect(&other, login("eva", "a wrong password")).await;
    }
    let answer = connect(&other, login("eva", PASSWORD)).await;
    assert_code(&answer, "too_many_tries");

    let begun = connect(&noor, login("noor", PASSWORD)).await;
    let answer = noor.round(&work, &hub, begun.body).await;
    assert_eq!(answer.body["result"], "connected", "{}", answer.body);
    let session = &answer.body["session"];
    assert_eq!(
        session["person"],
        json!({ "key": "noor", "name": "Noor" }),
        "the account from before"
    );
    let settings = noor.get(&work, "/v1/hub").await;
    assert_eq!(settings["not_linked"], json!(["Eva"]));
    assert_eq!(settings["old_passwords"], json!(["Eva"]));

    // A session from before is as good as the password, also to connect again.
    let mut catalog = Server::product(&pool, &CATALOG, 4002, &hub).await;
    catalog.old_accounts().await;
    let other = Browser::with_session(&catalog, &CATALOG, "per_1").await;
    other.log_in(&hub, "noor", PASSWORD).await;
    other.connect(&catalog, &hub).await;
    other.connect(&catalog, &hub).await;
    catalog.restart(&CATALOG).await;
    assert_eq!(
        hub.text("SELECT count(*)::text FROM products").await,
        "2",
        "a product that comes back is the same one"
    );
    // Someone who lost their permissions in the meantime.
    let url = start(&other, &catalog).await;
    let approved = other.at_hub(&hub, &url).await;
    catalog
        .sql("UPDATE local_accounts SET permissions = '{people:read}'")
        .await;
    let answer = other.back(&catalog, redirect(&approved.body)).await;
    assert_code(&answer, "invalid_request");
}

#[sqlx::test(migrations = false)]
async fn only_a_person_in_a_browser_starts_or_gives_access(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    noor.connect(&work, &hub).await;
    let new = json!({ "name": "x", "kind": "person",
        "permissions": ["people:read", "people:write", "accounts:write"] });
    let token = noor.ok(&work, "PUT", "/v1/tokens", new).await;
    let token = token["secret"].as_str().unwrap();
    // This one never looks at a token.
    let answer = work.call("POST", "/v1/hub/connect", token, json!({})).await;
    assert_code(&answer, "cross_site");
    let access = json!({ "permissions": ["people:read"] });
    for (method, path, body) in [
        ("PUT", "/v1/hub/people/per_x", access),
        ("PUT", "/v1/hub/everyone", json!({ "permissions": null })),
        ("DELETE", "/v1/hub/old-passwords", Value::Null),
    ] {
        let answer = work.call(method, path, token, body).await;
        assert_code(&answer, "session_required");
    }
}

#[sqlx::test(migrations = false)]
async fn only_an_administrator_in_a_browser_approves(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let url = start(&noor, &work).await;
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
    let headers = [("sec-fetch-site", "cross-site"), ("cookie", "polder-hub=x")];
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
    let url = start(&noor, &work).await;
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
    let url = start(&noor, &work).await;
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
    for verifier in [wrong, &verifier] {
        let answer = claim(&stolen, verifier, &work.address()).await;
        assert_code(&answer, "not_connected");
    }
    // Another product cannot use it.
    let other = code(&url).await;
    let answer = claim(&other, &verifier, "http://127.0.0.1:4009").await;
    assert_code(&answer, "not_connected");
    // Too old, or the administrator lost their rights.
    let old = code(&url).await;
    hub.sql("UPDATE approvals SET expires_at = now()").await;
    let answer = claim(&old, &verifier, &work.address()).await;
    assert_code(&answer, "not_connected");
    let demoted = code(&url).await;
    hub.sql("UPDATE local_accounts SET permissions = '{products:use}'")
        .await;
    let answer = claim(&demoted, &verifier, &work.address()).await;
    assert_code(&answer, "not_connected");
    hub.sql("UPDATE local_accounts SET permissions = NULL")
        .await;

    let good = code(&url).await;
    let answer = claim(&good, &verifier, &work.address()).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let answer = claim(&good, &verifier, &work.address()).await;
    assert_code(&answer, "not_connected");

    code(&url).await;
    let lasts = "SELECT (max(expires_at) <= now() + interval '60 seconds')::text FROM approvals";
    assert_eq!(hub.text(lasts).await, "true");
}

#[sqlx::test(migrations = false)]
async fn only_the_browser_that_started_finishes(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    // Someone sends an administrator the link to approve, and hopes to get a product.
    let mallory = Browser::default();
    let url = start(&mallory, &work).await;
    let approved = noor.at_hub(&hub, &url).await;
    let answer = noor.back(&work, redirect(&approved.body)).await;
    assert_code(&answer, "invalid_request");
    assert_eq!(state(&work).await, "new");
}

#[sqlx::test(migrations = false)]
async fn a_product_only_talks_to_an_address_that_is_a_hub(pool: PgPool) {
    let (hub, mut work, noor) = world(&pool).await;
    // Nothing there, a database, a server that sends us on, and the product itself.
    let elsewhere = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let moved = format!("http://{}", elsewhere.local_addr().unwrap());
    let target = hub.address();
    let router = axum::Router::new().fallback(move |uri: axum::http::Uri| async move {
        axum::response::Redirect::temporary(&format!("{target}{uri}"))
    });
    tokio::spawn(async move { axum::serve(elsewhere, router).await });
    let postgres = std::env::var("DATABASE_URL").unwrap();
    let port = postgres.rsplit(':').next().unwrap();
    let port = port.split('/').next().unwrap();
    let mut answers = Vec::new();
    for address in [
        "http://127.0.0.1:1",
        &format!("http://127.0.0.1:{port}"),
        &moved,
    ] {
        work.use_hub_at(&WORK, address).await;
        let answer = noor.send(&work, "POST", "/v1/hub/connect", json!({})).await;
        assert_code(&answer, "hub_unavailable");
        answers.push(answer.text);
    }
    // One answer for all, so that it tells nothing about what is there.
    assert!(answers.iter().all(|answer| *answer == answers[0]));
    let flows = "SELECT count(*)::text FROM sign_in_flows";
    assert_eq!(work.text(flows).await, "0");
}

#[sqlx::test(migrations = false)]
async fn a_product_that_was_removed_gets_no_answers(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    noor.connect(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", &["products:use"]).await;
    let products = noor.get(&hub, "/v1/products").await;
    let id = products["items"][0]["id"].as_str().unwrap();
    // Somebody without rights sees where they can go, and no more.
    let seen = eva.get(&hub, "/v1/products").await;
    assert_eq!(seen["items"][0]["name"], "Test Work");
    assert_eq!(seen["items"][0]["last_contact_at"], Value::Null);
    let answer = eva
        .send(&hub, "GET", "/v1/products/people", Value::Null)
        .await;
    assert_code(&answer, "missing_permission");
    let path = format!("/v1/products/{id}");
    let answer = eva.send(&hub, "DELETE", &path, Value::Null).await;
    assert_code(&answer, "more_than_you_have");

    let at_hub = {
        let start = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
        noor.at_hub(&hub, redirect(&start)).await
    };
    noor.ok(&hub, "DELETE", &path, Value::Null).await;
    // Someone who was on the way back, someone who starts, and the server that asks.
    let answer = noor.back(&work, redirect(&at_hub.body)).await;
    assert_code(&answer, "hub_refused");
    let start = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    let answer = noor.at_hub(&hub, redirect(&start)).await;
    assert_code(&answer, "not_found");
    let answer = noor.send(&work, "GET", "/v1/hub/people", Value::Null).await;
    assert_code(&answer, "hub_refused");
    let secret = work.text("SELECT client_secret FROM hub_connection").await;
    for _ in 0..10 {
        hub.call("GET", "/v1/connect/people", &secret, Value::Null)
            .await;
    }
    let answer = hub
        .call("GET", "/v1/connect/people", &secret, Value::Null)
        .await;
    assert_code(&answer, "too_many_tries");
    // Whoever is in stays in, and connecting again repairs it.
    assert!(noor.is_in(&work).await);
    noor.connect(&work, &hub).await;
    assert_eq!(noor.sign_in(&work, &hub).await.body["result"], "signed_in");
}
