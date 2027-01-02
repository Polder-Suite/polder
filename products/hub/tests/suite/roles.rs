//! Roles, private workspaces, and how the products follow them.

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, Server, assert_code},
};

/// Noor is an admin. Eva is a member of the organisation and of `general`. `secret` is
/// private and was made after Eva joined.
async fn world(pool: &PgPool) -> (Server, Browser, Browser) {
    let hub = Server::hub(pool).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    let eva = noor.invite(&hub, "eva", "member").await;
    let body = json!({ "name": "Secret", "private": true });
    noor.ok(&hub, "PUT", "/v1/workspaces/secret", body).await;
    (hub, noor, eva)
}

/// The keys in a list, in its order.
async fn keys(browser: &Browser, server: &Server, path: &str) -> Vec<String> {
    let list = browser.get(server, path).await;
    let items = list["items"].as_array().unwrap();
    items
        .iter()
        .map(|item| item["key"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrations = false)]
async fn a_private_workspace_is_not_shown_to_others(pool: PgPool) {
    let (hub, _, eva) = world(&pool).await;
    assert_eq!(keys(&eva, &hub, "/v1/workspaces").await, ["general"]);
    for (method, path, body) in [
        ("GET", "/v1/workspaces/{}/members", Value::Null),
        ("PUT", "/v1/workspaces/{}/members/eva", json!({})),
        ("DELETE", "/v1/workspaces/{}/members/noor", Value::Null),
        ("PUT", "/v1/workspaces/{}", json!({ "name": "Mine" })),
        ("POST", "/v1/workspaces/{}/archive", json!({})),
        ("POST", "/v1/workspaces/{}/restore", json!({})),
    ] {
        let hidden = path.replace("{}", "secret");
        let unknown = path.replace("{}", "nowhere");
        let hidden = eva.send(&hub, method, &hidden, body.clone()).await;
        let unknown = eva.send(&hub, method, &unknown, body).await;
        assert!(unknown.status.is_client_error(), "{method} {path}");
        assert_eq!(
            (hidden.status, hidden.text.replace("secret", "nowhere")),
            (unknown.status, unknown.text),
            "{method} {path}"
        );
    }
}

#[sqlx::test(migrations = false)]
async fn an_admin_of_a_workspace_runs_it_and_only_that(pool: PgPool) {
    let (hub, noor, eva) = world(&pool).await;
    let members = "/v1/workspaces/general/members";
    let seen = eva.get(&hub, members).await;
    assert_eq!(seen["can_manage"], false);
    assert_eq!(seen["others"], json!([]));
    let path = "/v1/workspaces/general";
    let refused = eva.send(&hub, "PUT", path, json!({ "name": "x" })).await;
    assert_code(&refused, "missing_permission");

    let admin = json!({ "role": "admin" });
    let path = "/v1/workspaces/secret/members/eva";
    noor.ok(&hub, "PUT", path, admin).await;
    let body = json!({ "name": "Ours", "private": false });
    let saved = eva.ok(&hub, "PUT", "/v1/workspaces/secret", body).await;
    assert_eq!(
        (&saved["name"], &saved["private"]),
        (&json!("Ours"), &json!(false))
    );
    let seen = eva.get(&hub, "/v1/workspaces/secret/members").await;
    assert_eq!(seen["can_manage"], true);
    let tom = "/v1/workspaces/secret/members/tom";
    let answer = eva.send(&hub, "PUT", tom, json!({})).await;
    assert_code(&answer, "not_found");
    noor.invite(&hub, "tom", "member").await;
    eva.ok(&hub, "PUT", tom, json!({})).await;
    eva.ok(&hub, "DELETE", tom, Value::Null).await;
    let answer = eva.send(&hub, "DELETE", tom, Value::Null).await;
    assert_code(&answer, "not_found");

    // Not to archive, restore or make one.
    for (method, path) in [
        ("POST", "/v1/workspaces/secret/archive"),
        ("POST", "/v1/workspaces/secret/restore"),
        ("PUT", "/v1/workspaces/new"),
    ] {
        let answer = eva.send(&hub, method, path, json!({ "name": "x" })).await;
        assert_code(&answer, "missing_permission");
    }
}

#[sqlx::test(migrations = false)]
async fn an_invitation_names_the_workspaces(pool: PgPool) {
    let (hub, noor, _) = world(&pool).await;
    noor.ok(&hub, "PUT", "/v1/people/tom", json!({ "name": "tom" }))
        .await;
    let path = "/v1/people/tom/sign-in-link";
    let body = json!({ "workspaces": ["secret"] });
    let link = noor.ok(&hub, "PUT", path, body).await;
    let tom = Browser::default();
    let answer = tom
        .join(&hub, link["secret"].as_str().unwrap(), "tom")
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    // `general` is open, so it is shown, but Tom is not a member of it.
    let listed = tom.get(&hub, "/v1/workspaces").await;
    let listed: Vec<(&str, bool)> = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            (
                w["key"].as_str().unwrap(),
                w["can_change"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(listed, [("general", false), ("secret", true)]);

    // With more than one and none named, none is filled in.
    let sam = noor.invite(&hub, "sam", "member").await;
    assert_eq!(keys(&sam, &hub, "/v1/workspaces").await, ["general"]);
}

async fn admins(hub: &Server) -> String {
    hub.text(
        "SELECT count(*)::text FROM local_accounts a
         WHERE (a.permissions IS NULL OR 'accounts:write' = ANY (a.permissions))
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = a.person_id)",
    )
    .await
}

#[sqlx::test(migrations = false)]
async fn the_last_admin_stays_also_with_two_changes_at_once(pool: PgPool) {
    let (hub, noor, eva) = world(&pool).await;
    let demote = json!({ "role": "member" });
    let own = "/v1/people/noor/role";
    let refused = noor.send(&hub, "PUT", own, demote.clone()).await;
    assert_code(&refused, "last_account");
    let answer = eva.send(&hub, "PUT", own, demote.clone()).await;
    assert_code(&answer, "missing_permission");

    for (by_noor, by_eva) in [
        ("/v1/people/eva/role", "/v1/people/noor/role"),
        ("/v1/people/noor/role", "/v1/people/eva/role"),
    ] {
        hub.sql("UPDATE local_accounts SET permissions = NULL")
            .await;
        let (one, two) = tokio::join!(
            noor.send(&hub, "PUT", by_noor, demote.clone()),
            eva.send(&hub, "PUT", by_eva, demote.clone()),
        );
        let done = [&one, &two].map(|answer| answer.status.is_success());
        assert_ne!(done, [true, true], "{} {}", one.body, two.body);
        assert_ne!(admins(&hub).await, "0");
    }

    // Demoting and blocking at once.
    hub.sql("UPDATE local_accounts SET permissions = NULL")
        .await;
    let (one, two) = tokio::join!(
        noor.send(&hub, "PUT", "/v1/people/eva/block", Value::Null),
        eva.send(&hub, "PUT", "/v1/people/noor/role", demote.clone()),
    );
    let done = [&one, &two].map(|answer| answer.status.is_success());
    assert_ne!(done, [true, true], "{} {}", one.body, two.body);
    assert_ne!(admins(&hub).await, "0");
}

#[sqlx::test(migrations = false)]
async fn who_is_an_admin_no_longer_loses_the_links_they_made(pool: PgPool) {
    let (hub, noor, eva) = world(&pool).await;
    let role = |role: &str| json!({ "role": role });
    let path = "/v1/people/eva/role";
    noor.ok(&hub, "PUT", path, role("admin")).await;
    eva.ok(&hub, "PUT", "/v1/people/tom", json!({ "name": "tom" }))
        .await;
    let secret = eva.invitation(&hub, "tom", "admin").await;
    noor.ok(&hub, "PUT", path, role("member")).await;
    let answer = Browser::default().join(&hub, &secret, "tom").await;
    assert_code(&answer, "not_found");
}

#[sqlx::test(migrations = false)]
async fn the_products_follow_who_is_a_member(pool: PgPool) {
    let hub = Server::hub(&pool).await;
    let work = Server::product(&pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", "member").await;
    let body = json!({ "name": "Secret", "private": true });
    noor.ok(&hub, "PUT", "/v1/workspaces/secret", body).await;
    eva.sign_in(&work, &hub).await;
    let new = json!({ "name": "script", "kind": "person",
        "products": { "work": ["people:read"] } });
    let token = eva.token(&hub, &work, new).await;
    let token = token["secret"].as_str().unwrap();
    let seen = async || {
        let list = work.call("GET", "/v1/workspaces", token, Value::Null).await;
        list.body["items"].as_array().unwrap().len()
    };
    let refresh = async || {
        noor.ok(&work, "POST", "/v1/hub/refresh", json!({})).await;
    };
    assert_eq!(seen().await, 1);

    let path = "/v1/workspaces/secret/members/eva";
    noor.ok(&hub, "PUT", path, json!({})).await;
    refresh().await;
    assert_eq!(seen().await, 2);
    noor.ok(&hub, "DELETE", path, Value::Null).await;
    // Signing in copies it too.
    eva.log_out(&work).await;
    eva.sign_in(&work, &hub).await;
    assert_eq!(seen().await, 1);
}
