//! Anybody can make a workspace in Hub, and each one stays by itself.

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::{CATALOG, WORK},
    world::{Browser, PASSWORD, Server, assert_code, redirect},
};

/// Noor set up Hub in "acme" and connected Work. Hub lets anybody sign up.
async fn world(pool: &PgPool) -> (Server, Server, Browser) {
    let mut hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.connect(&work, &hub).await;
    hub.open_sign_up().await;
    (hub, work, noor)
}

/// Someone who signed up, in their own browser.
async fn signed_up(hub: &Server, workspace: &str, key: &str) -> Browser {
    let browser = Browser::default();
    let answer = browser.sign_up(hub, workspace, key).await;
    assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);
    browser
}

fn keys(list: &Value) -> Vec<&str> {
    let items = list["items"].as_array().unwrap();
    items
        .iter()
        .map(|item| item["key"].as_str().unwrap())
        .collect()
}

#[sqlx::test(migrations = false)]
async fn sign_up_is_closed_unless_the_server_opens_it(pool: PgPool) {
    let mut hub = Server::hub(&pool).await;
    let eva = Browser::default();
    assert_code(&eva.sign_up(&hub, "globex", "eva").await, "sign_up_closed");
    hub.open_sign_up().await;
    // Also open, the first setup comes first.
    assert_code(&eva.sign_up(&hub, "globex", "eva").await, "sign_up_closed");
    let setup = eva.get(&hub, "/v1/setup").await;
    assert_eq!(setup, json!({ "needed": true, "sign_up": false }));
    assert_eq!(hub.text("SELECT count(*)::text FROM workspaces").await, "0");
}

#[sqlx::test(migrations = false)]
async fn a_workspace_name_is_taken_once(pool: PgPool) {
    let (hub, _, _) = world(&pool).await;
    let eva = Browser::default();
    assert_eq!(eva.get(&hub, "/v1/setup").await["sign_up"], true);
    let answer = eva.sign_up(&hub, "  ACME ", "eva").await;
    assert_eq!(answer.status, StatusCode::CONFLICT);
    assert_code(&answer, "workspace_taken");
    let answer = eva.sign_up(&hub, "globex", "Eva Jansen").await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST);

    let tom = Browser::default();
    let (a, b) = tokio::join!(
        eva.sign_up(&hub, "Globex", "eva"),
        tom.sign_up(&hub, "globex", "tom")
    );
    let mut statuses = [a.status, b.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::CREATED, StatusCode::CONFLICT]);
    assert_eq!(hub.text("SELECT count(*)::text FROM workspaces").await, "2");
}

#[sqlx::test(migrations = false)]
async fn sign_up_stops_after_too_many_tries(pool: PgPool) {
    let (hub, _, _) = world(&pool).await;
    let eva = Browser::default();
    for _ in 0..10 {
        assert_code(&eva.sign_up(&hub, "acme", "eva").await, "workspace_taken");
    }
    let answer = eva.sign_up(&hub, "globex", "eva").await;
    assert_code(&answer, "too_many_tries");
    assert!(answer.headers.contains_key("retry-after"));
}

#[sqlx::test(migrations = false)]
async fn a_new_workspace_uses_the_products(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let eva = signed_up(&hub, "Globex", "eva").await;
    let products = eva.get(&hub, "/v1/products").await;
    assert_eq!(products["can_connect"], false);
    assert_eq!(products["items"][0]["name"], "Test Work");
    assert_eq!(products["items"][0]["approved_by"], Value::Null);
    assert_eq!(noor.get(&hub, "/v1/products").await["can_connect"], true);

    let answer = eva.sign_in(&work, &hub).await;
    let session = &answer.body["session"];
    assert_eq!(session["workspace"]["name"], "Globex", "{}", answer.body);
    assert_eq!(session["permissions"], json!(WORK.permissions));
    assert_eq!(keys(&eva.get(&work, "/v1/people").await), ["eva"]);
    assert_eq!(keys(&noor.get(&work, "/v1/people").await), ["noor"]);
    assert_eq!(keys(&eva.get(&work, "/v1/hub/people").await), ["eva"]);
    assert_eq!(keys(&noor.get(&work, "/v1/hub/people").await), ["noor"]);
    let settings = eva.get(&work, "/v1/hub").await;
    assert_eq!(
        settings["connection"]["everyone_permissions"],
        json!(["people:read"])
    );

    // Whoever she invites gets the defaults.
    let tom = eva.invite(&hub, "tom", &["products:use"]).await;
    let answer = tom.sign_in(&work, &hub).await;
    let session = &answer.body["session"];
    assert_eq!(session["workspace"]["name"], "Globex", "{}", answer.body);
    assert_eq!(session["permissions"], json!(["people:read"]));
    assert_eq!(keys(&eva.get(&work, "/v1/people").await), ["eva", "tom"]);
    assert_eq!(keys(&noor.get(&work, "/v1/people").await), ["noor"]);
    assert_eq!(keys(&eva.get(&hub, "/v1/people").await), ["eva", "tom"]);
    assert_eq!(hub_workspaces(&work).await, "2");
}

async fn hub_workspaces(product: &Server) -> String {
    product
        .text("SELECT count(*)::text FROM hub_workspaces")
        .await
}

#[sqlx::test(migrations = false)]
async fn the_same_key_in_two_workspaces_is_two_people(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let other = signed_up(&hub, "globex", "noor").await;
    let answer = other.sign_in(&work, &hub).await;
    assert_eq!(answer.body["session"]["person"]["key"], "noor");
    assert_eq!(answer.body["session"]["workspace"]["name"], "globex");
    assert_eq!(
        noor.get(&work, "/v1/session").await["workspace"]["name"],
        "acme"
    );

    // With two accounts of one name, the workspace says which, in any case.
    let fresh = Browser::default();
    assert_code(&fresh.log_in(&hub, "noor", PASSWORD).await, "wrong_login");
    let body = json!({ "workspace": " GLOBEX ", "key": "noor", "password": PASSWORD });
    let answer = fresh.send(&hub, "POST", "/v1/session", body).await;
    assert_eq!(
        answer.body["workspace"]["name"], "globex",
        "{}",
        answer.body
    );
}

#[sqlx::test(migrations = false)]
async fn a_workspace_with_the_same_name_is_not_taken_over(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    // Made on the server of the product, for scripts.
    work.sql(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_scripts', 'Globex');
         INSERT INTO people (id, workspace_id, key, name)
         VALUES ('per_secret', 'wsp_scripts', 'secret', 'Secret');",
    )
    .await;
    let eva = signed_up(&hub, "Globex", "eva").await;
    let (first, second) = tokio::join!(eva.sign_in(&work, &hub), async {
        let tom = eva.invite(&hub, "tom", &["products:use"]).await;
        tom.sign_in(&work, &hub).await
    });
    for answer in [first, second] {
        let workspace = &answer.body["session"]["workspace"]["name"];
        assert_eq!(workspace, "Globex 2", "{}", answer.body);
    }
    assert!(!keys(&eva.get(&work, "/v1/people").await).contains(&"secret"));
    assert_eq!(hub_workspaces(&work).await, "2");
    assert_eq!(keys(&noor.get(&work, "/v1/people").await), ["noor"]);
}

#[sqlx::test(migrations = false)]
async fn another_workspace_cannot_decide_about_the_products(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let catalog = Server::product(&pool, &CATALOG, 4002, &hub).await;
    let eva = signed_up(&hub, "globex", "eva").await;
    eva.sign_in(&work, &hub).await;

    // Not approve, not remove.
    let start = noor
        .ok(&catalog, "POST", "/v1/hub/connect", json!({}))
        .await;
    let answer = eva.at_hub(&hub, redirect(&start)).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_code(&answer, "not_home_workspace");
    let products = noor.get(&hub, "/v1/products").await;
    let id = products["items"][0]["id"].as_str().unwrap();
    let path = format!("/v1/products/{id}");
    let answer = eva.send(&hub, "DELETE", &path, Value::Null).await;
    assert_code(&answer, "not_home_workspace");

    // Not reconnect a product, also with all permissions there.
    assert_eq!(eva.get(&work, "/v1/hub").await["can_connect"], false);
    assert_eq!(noor.get(&work, "/v1/hub").await["can_connect"], true);
    let answer = eva.send(&work, "POST", "/v1/hub/connect", json!({})).await;
    assert_code(&answer, "not_home_workspace");

    // Who gets in is set per workspace.
    let none = json!({ "permissions": null });
    noor.ok(&work, "PUT", "/v1/hub/everyone", none).await;
    let theirs = eva.get(&work, "/v1/hub").await;
    assert_eq!(
        theirs["connection"]["everyone_permissions"],
        json!(["people:read"])
    );
    let all = json!({ "permissions": ["people:read", "people:write"] });
    eva.ok(&work, "PUT", "/v1/hub/everyone", all).await;
    let ours = noor.get(&work, "/v1/hub").await;
    assert_eq!(ours["connection"]["everyone_permissions"], Value::Null);

    // Nobody gives access to someone of another workspace.
    let subject = noor.subject(&work, "noor").await;
    let path = format!("/v1/hub/people/{subject}");
    let body = json!({ "permissions": ["people:read"], "someone_new": true });
    let answer = eva.send(&work, "PUT", &path, body).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.body);
    assert_eq!(keys(&eva.get(&work, "/v1/people").await), ["eva"]);
}
