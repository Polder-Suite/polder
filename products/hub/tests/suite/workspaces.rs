//! Hub makes the workspaces and the products copy them.

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, SECRET, Server, assert_code},
};

/// Noor set up Hub in "acme" and signed in to Work.
async fn world(pool: &PgPool) -> (Server, Server, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    (hub, work, noor)
}

/// Keys with their name, and a star after an archived one.
async fn listed(browser: &Browser, server: &Server) -> Vec<String> {
    let list = browser.get(server, "/v1/workspaces").await;
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|workspace| {
            let archived = if workspace["archived"] == true {
                "*"
            } else {
                ""
            };
            let key = workspace["key"].as_str().unwrap();
            let name = workspace["name"].as_str().unwrap();
            format!("{key}={name}{archived}")
        })
        .collect()
}

async fn save(browser: &Browser, hub: &Server, key: &str, name: &str) -> Value {
    let path = format!("/v1/workspaces/{key}");
    browser.ok(hub, "PUT", &path, json!({ "name": name })).await
}

async fn refresh(browser: &Browser, server: &Server) -> Value {
    browser
        .ok(server, "POST", "/v1/hub/refresh", json!({}))
        .await
}

#[sqlx::test(migrations = false)]
async fn only_hub_makes_and_changes_workspaces(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    assert_eq!(listed(&noor, &hub).await, ["general=General"]);
    let web = save(&noor, &hub, "web", " Web ").await;
    assert_eq!(
        web,
        json!({ "key": "web", "name": "Web", "archived": false, "private": false, "can_change": true })
    );
    save(&noor, &hub, "web", "Website").await;
    assert_eq!(
        listed(&noor, &hub).await,
        ["general=General", "web=Website"]
    );
    for (path, body) in [
        ("/v1/workspaces/Web", json!({ "name": "x" })),
        ("/v1/workspaces/x", json!({ "name": " " })),
        ("/v1/workspaces/x", json!({ "name": "x", "secret": true })),
    ] {
        let refused = noor.send(&hub, "PUT", path, body).await;
        assert!(refused.status.is_client_error(), "{path}");
    }

    let archive = "/v1/workspaces/web/archive";
    let restore = "/v1/workspaces/web/restore";
    let gone = noor.ok(&hub, "POST", archive, json!({})).await;
    assert_eq!(gone["archived"], true);
    let last = noor
        .send(&hub, "POST", "/v1/workspaces/general/archive", json!({}))
        .await;
    assert_code(&last, "last_workspace");
    let back = noor.ok(&hub, "POST", restore, json!({})).await;
    assert_eq!(back["archived"], false);
    let missing = noor
        .send(&hub, "POST", "/v1/workspaces/nope/archive", json!({}))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    // Everyone can list, and only who manages Hub changes.
    let tom = noor.invite(&hub, "tom", "member").await;
    assert_eq!(listed(&tom, &hub).await.len(), 2);
    for (method, path) in [
        ("PUT", "/v1/workspaces/mine"),
        ("POST", archive),
        ("POST", restore),
    ] {
        let refused = tom.send(&hub, method, path, json!({ "name": "x" })).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    // A product cannot change them at all.
    let refused = noor
        .send(&work, "PUT", "/v1/workspaces/web", json!({ "name": "x" }))
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.body);

    // What products ask needs the secret of the suite.
    for secret in ["", "wrong-secret-that-is-long-enough-to-try"] {
        let refused = hub
            .call("GET", "/v1/suite/workspaces", secret, Value::Null)
            .await;
        assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    }
    let all = hub
        .call("GET", "/v1/suite/workspaces", SECRET, Value::Null)
        .await;
    assert_eq!(all.status, StatusCode::OK, "{}", all.body);
    assert_eq!(all.body["workspaces"].as_array().unwrap().len(), 2);
}

#[sqlx::test(migrations = false)]
async fn an_organisation_has_a_limited_number_of_workspaces(pool: PgPool) {
    let (hub, _work, noor) = world(&pool).await;
    // With the one that is there, one fewer than the most.
    sqlx::query(
        "INSERT INTO workspaces (id, organisation_id, key, name)
         SELECT 'wsk_' || n, w.organisation_id, 'w-' || n, 'W' || n
         FROM workspaces w, generate_series(1, 498) AS n",
    )
    .execute(&hub.pool)
    .await
    .unwrap();
    save(&noor, &hub, "last", "Last").await;
    let body = json!({ "name": "More" });
    let refused = noor.send(&hub, "PUT", "/v1/workspaces/more", body).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.body);
    assert_code(&refused, "too_many_workspaces");
    // Those that are there can still change.
    let renamed = save(&noor, &hub, "last", "Renamed").await;
    assert_eq!(renamed["name"], "Renamed");
}

#[sqlx::test(migrations = false)]
async fn a_product_copies_them_and_never_waits_for_hub(pool: PgPool) {
    let (mut hub, work, noor) = world(&pool).await;
    // Signing in copied it, and what was here is now the one of Hub.
    assert_eq!(listed(&noor, &work).await, ["general=General"]);
    let before = work.text("SELECT id FROM workspaces").await;
    let linked = "SELECT hub_id FROM workspaces WHERE key = 'general'";
    assert!(work.text(linked).await.starts_with("wsk_"));

    save(&noor, &hub, "web", "Web").await;
    assert_eq!(listed(&noor, &work).await, ["general=General"]);
    assert_eq!(refresh(&noor, &work).await, json!({ "refreshed": true }));
    assert_eq!(listed(&noor, &work).await, ["general=General", "web=Web"]);

    save(&noor, &hub, "general", "Everything").await;
    noor.ok(&hub, "POST", "/v1/workspaces/web/archive", json!({}))
        .await;
    let (one, two) = tokio::join!(refresh(&noor, &work), refresh(&noor, &work));
    assert_eq!((&one, &two), (&json!({ "refreshed": true }), &one));
    let now = ["general=Everything", "web=Web*"];
    assert_eq!(listed(&noor, &work).await, now);
    let kept = "SELECT id FROM workspaces WHERE key = 'general'";
    assert_eq!(work.text(kept).await, before);

    hub.stop().await;
    assert_eq!(refresh(&noor, &work).await, json!({ "refreshed": false }));
    assert_eq!(listed(&noor, &work).await, now);
}

#[sqlx::test(migrations = false)]
async fn an_organisation_only_has_its_own(pool: PgPool) {
    let (mut hub, work, noor) = world(&pool).await;
    hub.open_sign_up().await;
    save(&noor, &hub, "secret", "Secret").await;
    let eva = Browser::default();
    let answer = eva.sign_up(&hub, "eva").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(listed(&eva, &hub).await, ["general=General"]);
    // The same key is another workspace for them.
    save(&eva, &hub, "secret", "Theirs").await;
    eva.sign_in(&work, &hub).await;
    refresh(&eva, &work).await;
    refresh(&noor, &work).await;
    assert_eq!(
        listed(&eva, &work).await,
        ["general=General", "secret=Theirs"]
    );
    assert_eq!(
        listed(&noor, &work).await,
        ["general=General", "secret=Secret"]
    );
}

#[sqlx::test(migrations = false)]
async fn only_a_person_who_is_signed_in_refreshes(pool: PgPool) {
    let (_hub, work, noor) = world(&pool).await;
    let new = json!({ "name": "script", "kind": "agent",
        "permissions": ["people:read"] });
    let made = noor.ok(&work, "PUT", "/v1/tokens", new).await;
    let secret = made["secret"].as_str().unwrap();
    let refused = work
        .call("POST", "/v1/hub/refresh", secret, json!({}))
        .await;
    assert_code(&refused, "session_required");
    let allowed = work
        .call("GET", "/v1/workspaces", secret, Value::Null)
        .await;
    assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.body);
    let refused = work.call("POST", "/v1/hub/refresh", "", json!({})).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = false)]
async fn limits_count_who_can_log_in_and_the_workspaces(pool: PgPool) {
    let (hub, _work, noor) = world(&pool).await;
    let none = noor.get(&hub, "/v1/limits").await;
    assert_eq!(none["items"], json!([]));
    let limit = async |resource, most| {
        polder_testing::limit(&hub.pool, &polder_hub::PRODUCT, resource, most).await;
    };

    limit("workspaces", 1).await;
    let body = json!({ "name": "More" });
    let refused = noor.send(&hub, "PUT", "/v1/workspaces/more", body).await;
    assert_code(&refused, "limit_reached");
    save(&noor, &hub, "general", "Renamed").await;

    // An open invitation counts, and someone who never logs in does not.
    limit("accounts", 2).await;
    let eva = noor.invitation(&hub, "eva", "member").await;
    noor.ok(&hub, "PUT", "/v1/people/tom", json!({ "name": "Tom" }))
        .await;
    let invite = async || {
        let path = "/v1/people/tom/sign-in-link";
        noor.send(&hub, "PUT", path, json!({ "role": "member" }))
            .await
    };
    assert_code(&invite().await, "limit_reached");
    // It still works for who has it, and blocking makes room, but not for two.
    let joined = Browser::default().join(&hub, &eva, "eva").await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
    let block = "/v1/people/eva/block";
    noor.ok(&hub, "PUT", block, Value::Null).await;
    let invited = invite().await;
    assert_eq!(invited.status, StatusCode::OK, "{}", invited.body);
    let refused = noor.send(&hub, "DELETE", block, Value::Null).await;
    assert_code(&refused, "limit_reached");

    let list = noor.get(&hub, "/v1/limits").await;
    let accounts = &list["items"][0];
    assert_eq!(accounts["resource"], "accounts", "{list}");
    assert_eq!(accounts["used"], 2);
}
