//! Who from Hub gets in to a product, as whom, and with which role.

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, Server, assert_code},
};

/// Noor is an admin and Eva a member. Noor used the product already.
async fn world(pool: &PgPool) -> (Server, Server, Browser, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", "member").await;
    (hub, work, noor, eva)
}

fn of_a_member() -> Value {
    let mut permissions = WORK.permissions.to_vec();
    permissions.retain(|permission| *permission != "accounts:write");
    json!(permissions)
}

async fn role(noor: &Browser, hub: &Server, key: &str, role: &str) {
    let path = format!("/v1/people/{key}/role");
    noor.ok(hub, "PUT", &path, json!({ "role": role })).await;
}

#[sqlx::test(migrations = false)]
async fn everybody_in_hub_gets_in_with_the_permissions_of_their_role(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    // A person with her key may be someone else, so she gets another one.
    noor.ok(&work, "PUT", "/v1/people/eva", json!({ "name": "Eva" }))
        .await;
    let answer = eva.sign_in(&work, &hub).await;
    let session = &answer.body["session"];
    assert_eq!(session["person"], json!({ "key": "eva-2", "name": "eva" }));
    assert_eq!(session["permissions"], of_a_member());
    assert_eq!(session["role"], "member");
    let session = noor.get(&work, "/v1/session").await;
    assert_eq!(session["permissions"], json!(WORK.permissions));
    assert_eq!(session["role"], "admin");

    let settings = noor.get(&work, "/v1/hub").await;
    let expected = json!({ "hub": { "name": "Polder Hub", "address": hub.address() } });
    assert_eq!(settings, expected);
}

#[sqlx::test(migrations = false)]
async fn a_role_that_is_taken_away_is_gone_at_the_next_copy_also_for_tokens(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    role(&noor, &hub, "eva", "admin").await;
    let answer = eva.sign_in(&work, &hub).await;
    assert_eq!(answer.body["session"]["role"], "admin", "{}", answer.body);
    let new = json!({ "name": "script", "kind": "person",
        "products": { "work": ["accounts:write"] } });
    let token = eva.token(&hub, &work, new).await;
    let token = token["secret"].as_str().unwrap();
    let session = work.call("GET", "/v1/session", token, Value::Null).await;
    assert_eq!(session.body["role"], "admin", "{}", session.body);

    role(&noor, &hub, "eva", "member").await;
    noor.ok(&work, "POST", "/v1/hub/refresh", json!({})).await;
    let session = work.call("GET", "/v1/session", token, Value::Null).await;
    assert_eq!(session.body["role"], "member", "{}", session.body);
    assert_eq!(session.body["permissions"], json!([]));
    let session = eva.sign_in(&work, &hub).await.body["session"].clone();
    assert_eq!(session["permissions"], of_a_member());

    // The last admin stays one.
    let path = "/v1/people/noor/role";
    let answer = noor
        .send(&hub, "PUT", path, json!({ "role": "member" }))
        .await;
    assert_code(&answer, "last_account");
    // And a member cannot make anybody an admin.
    let eva_at_hub = Browser::default();
    eva_at_hub
        .github(&hub, crate::fake_github::id_of("eva"), "eva", json!({}))
        .await;
    let answer = eva_at_hub
        .send(
            &hub,
            "PUT",
            "/v1/people/eva/role",
            json!({ "role": "admin" }),
        )
        .await;
    assert_code(&answer, "missing_permission");
}

#[sqlx::test(migrations = false)]
async fn an_admin_can_say_which_person_here_someone_is(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    for key in ["eva", "e-visser"] {
        let path = format!("/v1/people/{key}");
        noor.ok(&work, "PUT", &path, json!({ "name": "Eva" })).await;
    }
    let subject = noor.subject(&work, "eva").await;
    let people = noor.get(&work, "/v1/hub/people").await;
    let shown = people["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|person| person["key"] == "eva")
        .unwrap();
    let expected = json!({
        "subject": subject, "key": "eva", "name": "eva", "blocked": false,
        "person_key": null, "same_key": true,
    });
    assert_eq!(shown, &expected);

    let path = format!("/v1/hub/people/{subject}");
    let is = |key: &str| json!({ "same_as": key });
    let answer = noor.send(&work, "PUT", &path, is("ghost")).await;
    assert_code(&answer, "not_found");
    let answer = noor.send(&work, "PUT", &path, is("noor")).await;
    assert_code(&answer, "already_linked");
    let answer = noor
        .send(&work, "PUT", "/v1/hub/people/per_unknown", is("eva"))
        .await;
    assert_code(&answer, "not_found");
    let answer = noor.ok(&work, "PUT", &path, is("e-visser")).await;
    assert_eq!(answer["key"], "e-visser", "{answer}");
    eva.sign_in(&work, &hub).await;
    let session = eva.get(&work, "/v1/session").await;
    assert_eq!(session["person"]["key"], "e-visser");
    // One human is one person on both sides.
    let answer = noor.send(&work, "PUT", &path, is("eva")).await;
    assert_code(&answer, "already_linked");

    // A member cannot do this, and not see who is in Hub.
    let answer = eva.send(&work, "PUT", &path, is("eva")).await;
    assert_code(&answer, "missing_permission");
    let answer = eva.send(&work, "GET", "/v1/hub/people", Value::Null).await;
    assert_code(&answer, "missing_permission");
}

#[sqlx::test(migrations = false)]
async fn deleting_an_account_reaches_only_the_one_who_asks(pool: PgPool) {
    let (hub, _work, noor, eva) = world(&pool).await;
    let preview = eva.get(&hub, "/v1/account/deletion").await;
    let own = json!({ "name": "acme", "deleted": false, "needs_admin": false });
    assert_eq!(preview, json!({ "organisations": [own] }));
    let body = json!({ "delete_organisations": [] });
    eva.ok(&hub, "POST", "/v1/account/delete", body).await;
    assert!(!eva.is_in(&hub).await);
    assert!(noor.is_in(&hub).await);
    let people = noor.get(&hub, "/v1/people").await;
    assert_eq!(people["items"][1]["key"], "noor", "{people}");
}

#[sqlx::test(migrations = false)]
async fn naming_an_organisation_needs_to_have_come_back_from_github(pool: PgPool) {
    let (hub, _work, _noor, eva) = world(&pool).await;
    // Being signed in is not enough.
    let body = json!({ "state": "made-up", "organisation": "Globex" });
    let answer = eva.send(&hub, "POST", "/v1/login/organisation", body).await;
    assert_code(&answer, "invalid_request");
}

#[sqlx::test(migrations = false)]
async fn only_an_admin_renames_the_organisation_and_the_products_follow(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    let new = json!({ "name": "Polder Suite" });
    let refused = eva.send(&hub, "PUT", "/v1/organisation", new.clone()).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);

    let empty = noor
        .send(&hub, "PUT", "/v1/organisation", json!({ "name": "  " }))
        .await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST, "{}", empty.body);

    let before = noor.get(&work, "/v1/session").await;
    noor.ok(&hub, "PUT", "/v1/organisation", new).await;
    let session = noor.get(&hub, "/v1/session").await;
    assert_eq!(session["organisation"]["name"], "Polder Suite");
    assert_ne!(before["organisation"], session["organisation"]);

    eva.sign_in(&work, &hub).await;
    let session = noor.get(&work, "/v1/session").await;
    assert_eq!(session["organisation"]["name"], "Polder Suite");
}

#[sqlx::test(migrations = false)]
async fn an_organisation_cannot_take_the_name_of_another(pool: PgPool) {
    let (mut hub, _, noor, _) = world(&pool).await;
    hub.open_sign_up().await;
    let bo = Browser::default();
    bo.sign_up(&hub, "Globex").await;
    let taken = json!({ "name": "globex" });
    let answer = noor.send(&hub, "PUT", "/v1/organisation", taken).await;
    assert_code(&answer, "name_taken");
}
