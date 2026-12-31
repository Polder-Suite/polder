//! Signing in with Hub, and which account is whose.

use polder_testing::{Answer, send, send_form};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::{CATALOG, WORK},
    world::{Browser, PASSWORD, Server, assert_code, parse, redirect, with},
};

/// Noor runs Hub and Work, which are connected. Eva is only in Hub.
async fn world(pool: &PgPool) -> (Server, Server, Browser, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.connect(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", &["products:use"]).await;
    (hub, work, noor, eva)
}

/// Sends the form that a product sends for a code.
async fn token(hub: &Server, fields: &[(&str, &str)]) -> Answer {
    let form = openidconnect::url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(fields)
        .finish();
    let answer = send_form(&hub.router, "/v1/oauth/token", &hub.host, &form).await;
    assert_eq!(answer.headers["cache-control"], "no-store");
    answer
}

#[sqlx::test(migrations = false)]
async fn someone_signed_in_at_hub_gets_in_without_a_password(pool: PgPool) {
    let (hub, work, noor, _) = world(&pool).await;
    noor.log_out(&work).await;
    assert!(!noor.is_in(&work).await);
    let start = json!({ "return_to": "/projects/PAY" });
    let start = noor.ok(&work, "POST", "/v1/hub/sign-in", start).await;
    let answer = noor.round(&work, &hub, start).await;
    assert_eq!(answer.body["result"], "signed_in");
    assert_eq!(answer.body["return_to"], "/projects/PAY");
    assert_eq!(answer.body["session"]["person"]["key"], "noor");
    assert!(noor.is_in(&work).await);
    // Not signed in at Hub is not signed in here.
    let stranger = Browser::default();
    let start = stranger
        .ok(&work, "POST", "/v1/hub/sign-in", json!({}))
        .await;
    let answer = stranger.at_hub(&hub, redirect(&start)).await;
    assert_code(&answer, "unauthorized");
}

#[sqlx::test(migrations = false)]
async fn signing_in_never_leads_to_another_site(pool: PgPool) {
    let (hub, work, noor, _) = world(&pool).await;
    for page in ["//evil.example", "https://evil.example", "/\\evil.example"] {
        let body = json!({ "return_to": page });
        let answer = noor.send(&work, "POST", "/v1/hub/sign-in", body).await;
        assert_code(&answer, "invalid_request");
    }
    let start = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    let url = redirect(&start);
    for wrong in [
        "https://evil.example/signed-in",
        "http://127.0.0.1:4001/signed-in/",
        "http://127.0.0.1:4001/signed-in?a=b",
        "http://127.0.0.1:4001/other",
        "http://127.0.0.1:4002/signed-in",
        "http://127.0.0.1:4001",
    ] {
        let answer = noor.at_hub(&hub, &with(url, "redirect_uri", wrong)).await;
        assert_code(&answer, "invalid_request");
        assert!(answer.body.get("redirect").is_none());
    }
    // Only the code flow with a real challenge.
    for (name, value) in [
        ("response_type", "token"),
        ("code_challenge_method", "plain"),
        ("code_challenge", ""),
        ("state", ""),
        ("nonce", ""),
    ] {
        let answer = noor.at_hub(&hub, &with(url, name, value)).await;
        assert_code(&answer, "invalid_request");
    }
    let unknown = noor.at_hub(&hub, &with(url, "client_id", "prd_x")).await;
    assert_code(&unknown, "not_found");
}

#[sqlx::test(migrations = false)]
async fn nobody_can_sign_someone_else_in_as_themselves(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    // Eva stops halfway and gives Noor the address she would go back to.
    let start = eva.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    let at_hub = eva.at_hub(&hub, redirect(&start)).await;
    let before = noor.get(&work, "/v1/session").await;
    let answer = noor.back(&work, redirect(&at_hub.body)).await;
    assert_code(&answer, "invalid_request");
    // Also when Noor is in the middle of signing in herself.
    let own = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    let state = parse(redirect(&own).split_once('?').unwrap().1);
    let mixed = with(
        redirect(&at_hub.body),
        "state",
        state["state"].as_str().unwrap(),
    );
    let answer = noor.back(&work, &mixed).await;
    assert_code(&answer, "hub_unavailable");
    assert_eq!(noor.get(&work, "/v1/session").await, before);
    // Another site cannot finish it for her either.
    let headers = [("sec-fetch-site", "cross-site")];
    let claim = json!({ "state": "x", "key": "eva", "password": PASSWORD });
    for (path, body) in [
        ("/v1/hub/finish", json!({ "state": "x", "code": "x" })),
        ("/v1/hub/sign-in", json!({})),
        ("/v1/hub/claim-account", claim),
        ("/v1/hub/new-account", json!({ "state": "x" })),
        ("/v1/hub/connect", json!({})),
        ("/v1/sign-in-links/use", json!({ "secret": "x" })),
    ] {
        let answer = send(&work.router, "POST", path, &headers, body).await;
        assert_code(&answer, "cross_site");
    }
}

#[sqlx::test(migrations = false)]
async fn signing_in_starts_a_new_session(pool: PgPool) {
    let (hub, work, noor, _) = world(&pool).await;
    // Someone planted a session in this browser before.
    noor.log_out(&work).await;
    let sessions = "SELECT count(*)::text FROM tokens WHERE is_session AND revoked_at IS NULL";
    let before: i32 = work.text(sessions).await.parse().unwrap();
    noor.sign_in(&work, &hub).await;
    let after: i32 = work.text(sessions).await.parse().unwrap();
    assert_eq!(after, before + 1);
    // The way back works once.
    let start = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    let at_hub = noor.at_hub(&hub, redirect(&start)).await;
    let back = redirect(&at_hub.body);
    assert_eq!(noor.back(&work, back).await.status, 200);
    assert_code(&noor.back(&work, back).await, "invalid_request");
}

#[sqlx::test(migrations = false)]
async fn a_code_works_once_for_one_product(pool: PgPool) {
    let (hub, work, noor, _) = world(&pool).await;
    let catalog = Server::product(&pool, &CATALOG, 4002, &hub).await;
    noor.connect(&catalog, &hub).await;
    let credentials = async |server: &Server| {
        let id = server.text("SELECT client_id FROM hub_connection").await;
        let secret = server
            .text("SELECT client_secret FROM hub_connection")
            .await;
        (id, secret)
    };
    let (work_id, work_secret) = credentials(&work).await;
    let (catalog_id, catalog_secret) = credentials(&catalog).await;
    let back = format!("{}/signed-in", work.address());
    let catalog_back = format!("{}/signed-in", catalog.address());
    let code = async || {
        work.sql("DELETE FROM sign_in_flows").await;
        let start = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
        let at_hub = noor.at_hub(&hub, redirect(&start)).await;
        let code = parse(redirect(&at_hub.body).split_once('?').unwrap().1)["code"].clone();
        let verifier = work.text("SELECT verifier FROM sign_in_flows").await;
        (code.as_str().unwrap().to_owned(), verifier)
    };
    let ask = async |id: &str, secret: &str, code: &str, back: &str, verifier: &str| {
        let fields = [
            ("grant_type", "authorization_code"),
            ("client_id", id),
            ("client_secret", secret),
            ("code", code),
            ("redirect_uri", back),
            ("code_verifier", verifier),
        ];
        token(&hub, &fields).await
    };
    let (found, verifier) = code().await;
    // Another product, with its own credentials or with a mix.
    let answer = ask(&catalog_id, &catalog_secret, &found, &back, &verifier).await;
    assert_eq!(answer.body["error"], "invalid_grant");
    let answer = ask(
        &catalog_id,
        &catalog_secret,
        &found,
        &catalog_back,
        &verifier,
    )
    .await;
    assert_eq!(answer.body["error"], "invalid_grant");
    let answer = ask(&work_id, &catalog_secret, &found, &back, &verifier).await;
    assert_eq!(answer.status, 401);
    assert_eq!(answer.body["error"], "invalid_client");
    // It still works for the product it is for, once.
    let answer = ask(&work_id, &work_secret, &found, &back, &verifier).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let answer = ask(&work_id, &work_secret, &found, &back, &verifier).await;
    assert_eq!(answer.body["error"], "invalid_grant");

    let wrong = "polder_0000000000000000000000000000000000000000000";
    let (found, _) = code().await;
    let answer = ask(&work_id, &work_secret, &found, &back, wrong).await;
    assert_eq!(answer.body["error"], "invalid_grant");
    let (found, verifier) = code().await;
    let answer = ask(&work_id, &work_secret, &found, &catalog_back, &verifier).await;
    assert_eq!(answer.body["error"], "invalid_grant");
    let (found, verifier) = code().await;
    let fresh =
        "SELECT (max(expires_at) <= now() + interval '60 seconds')::text FROM sign_in_codes";
    assert_eq!(hub.text(fresh).await, "true");
    let stored = hub
        .text("SELECT string_agg(c::text, ' ') FROM sign_in_codes c")
        .await;
    assert!(!stored.contains(&found));
    hub.sql("UPDATE sign_in_codes SET expires_at = now()").await;
    let answer = ask(&work_id, &work_secret, &found, &back, &verifier).await;
    assert_eq!(answer.body["error"], "invalid_grant");

    // A product that was removed.
    let (found, verifier) = code().await;
    hub.sql("UPDATE products SET removed_at = now(), secret_hash = NULL")
        .await;
    let answer = ask(&work_id, &work_secret, &found, &back, &verifier).await;
    assert_eq!(answer.body["error"], "invalid_client");
    // Guessing stops, and says when it may go on.
    let mut last = answer;
    for _ in 0..12 {
        last = ask("x", "x", "x", &back, &verifier).await;
    }
    assert_eq!(last.status, 429);
    assert!(last.headers.contains_key("retry-after"));
}

/// Checks the answers of something that claims to be Hub.
#[sqlx::test(migrations = false)]
async fn a_product_checks_what_hub_says(pool: PgPool) {
    let (hub, work, noor, _) = world(&pool).await;
    let start = noor.ok(&work, "POST", "/v1/hub/sign-in", json!({})).await;
    let at_hub = noor.at_hub(&hub, redirect(&start)).await;
    let back = redirect(&at_hub.body).to_owned();
    // The nonce that comes back must be the one of this browser.
    hub.sql("UPDATE sign_in_codes SET nonce = 'another'").await;
    assert_code(&noor.back(&work, &back).await, "hub_unavailable");
    let found = hub.call("GET", "/v1/oauth/keys", "", Value::Null).await;
    assert_eq!(found.body["keys"].as_array().unwrap().len(), 1);
    assert_eq!(found.body["keys"][0]["crv"], "Ed25519");
    assert!(found.body["keys"][0].get("d").is_none());
}
