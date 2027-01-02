//! Deleting your own account in Hub, and what the products do when they hear of it.
//!
//! The one who leaves is called "luuk": no id or hash has those letters together, so a
//! search for it finds only what is about them.

use axum::http::StatusCode;
use polder_core::{config::SuiteSecret, hub};
use polder_testing::{naming, rows};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    blocking::{make_token, token_status},
    product::WORK,
    world::{Browser, SECRET, Server, assert_code},
};

async fn check(work: &Server, address: &str) -> Result<usize, String> {
    let secret = SuiteSecret::new(SECRET).unwrap();
    hub::check_people(&work.pool, &WORK, address, &secret).await
}

/// Noor set up "acme". Luuk signed up, and so has an organisation of their own, and then
/// joined "acme" as a member. Both used Work.
async fn world(pool: &PgPool) -> (Server, Server, Browser, Browser) {
    let mut hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    hub.open_sign_up().await;
    let luuk = Browser::default();
    assert_eq!(luuk.sign_up(&hub, "luuk").await.status, StatusCode::OK);
    luuk.sign_in(&work, &hub).await;
    let invitation = noor.invitation(&hub, "luuk", "member").await;
    let answer = luuk.join(&hub, &invitation, "luuk").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    luuk.sign_in(&work, &hub).await;
    (hub, work, noor, luuk)
}

fn outcome(name: &str, deleted: bool, needs_admin: bool) -> Value {
    json!({ "name": name, "deleted": deleted, "needs_admin": needs_admin })
}

fn agreeing(names: &[&str]) -> Value {
    json!({ "delete_organisations": names })
}

fn deleted_people(list: &Value) -> Vec<&Value> {
    let items = list["items"].as_array().unwrap();
    items
        .iter()
        .filter(|person| person["deleted"] == true)
        .collect()
}

#[sqlx::test(migrations = false)]
async fn a_shared_organisation_stays_and_your_own_goes(pool: PgPool) {
    let (hub, work, noor, luuk) = world(&pool).await;
    let hub_token = make_token(
        &luuk,
        &hub,
        &hub,
        "hub",
        "person",
        "Hub script",
        "products:use",
    )
    .await;
    let work_token = make_token(
        &luuk,
        &hub,
        &work,
        "work",
        "person",
        "Work script",
        "people:read",
    )
    .await;
    let agent_token = make_token(
        &luuk,
        &hub,
        &work,
        "work",
        "agent",
        "Assistant",
        "people:read",
    )
    .await;
    let service_token =
        make_token(&noor, &hub, &work, "work", "service", "CI", "people:read").await;

    let preview = luuk.get(&hub, "/v1/account/deletion").await;
    let expected = [outcome("acme", false, false), outcome("luuk", true, false)];
    assert_eq!(preview, json!({ "organisations": expected }));

    let path = "/v1/account/delete";
    let answer = luuk.send(&hub, "POST", path, agreeing(&["luuk"])).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.body);
    let cookie = answer.headers["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("Max-Age=0"), "{cookie}");

    // Signed out of Hub, with nothing left that names them.
    assert!(!luuk.is_in(&hub).await);
    assert_eq!(
        token_status(&hub, "/v1/products", &hub_token).await,
        StatusCode::UNAUTHORIZED
    );
    let found = naming(rows(&hub.pool).await, &["luuk"], &[]);
    assert_eq!(found, []);
    assert_eq!(
        hub.text("SELECT count(*)::text FROM linked_accounts").await,
        "1"
    );
    let people = noor.get(&hub, "/v1/people").await;
    let gone = deleted_people(&people);
    assert_eq!(gone.len(), 1, "{people}");
    assert_eq!(gone[0]["key"], "deleted-person");
    assert_eq!(gone[0]["name"], "Deleted person");
    assert!(noor.is_in(&hub).await);

    // Work has not heard of it yet. A Hub that cannot be reached changes nothing.
    assert!(check(&work, "http://127.0.0.1:9").await.is_err());
    assert!(luuk.is_in(&work).await);

    check(&work, &hub.address()).await.unwrap();
    assert!(!luuk.is_in(&work).await);
    for token in [&work_token, &agent_token] {
        assert_eq!(
            token_status(&work, "/v1/people", token).await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        token_status(&work, "/v1/people", &service_token).await,
        StatusCode::OK
    );
    let found = naming(rows(&work.pool).await, &["luuk"], &[]);
    assert_eq!(found, []);
    let people = noor.get(&work, "/v1/people").await;
    assert_eq!(deleted_people(&people).len(), 1, "{people}");
    assert_eq!(
        work.text("SELECT count(*)::text FROM organisations").await,
        "1"
    );
    assert!(noor.is_in(&work).await);

    // When a token was used is saved apart from the request, so wait for that first.
    let unsaved =
        "SELECT count(*)::text FROM tokens WHERE kind = 'service' AND last_used_at IS NULL";
    for _ in 0..100 {
        if work.text(unsaved).await == "0" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    // Asking again changes nothing.
    let before = rows(&work.pool).await;
    assert_eq!(check(&work, &hub.address()).await.unwrap(), 0);
    assert_eq!(rows(&work.pool).await, before);

    // The same GitHub account can start again, as someone new.
    let again = Browser::default();
    assert_eq!(again.sign_up(&hub, "luuk").await.status, StatusCode::OK);
    let preview = again.get(&hub, "/v1/account/deletion").await;
    assert_eq!(
        preview,
        json!({ "organisations": [outcome("luuk", true, false)] })
    );
}

#[sqlx::test(migrations = false)]
async fn only_a_person_who_is_signed_in_and_agrees_to_what_happens_can_delete(pool: PgPool) {
    let (hub, _work, _noor, luuk) = world(&pool).await;
    let token = make_token(&luuk, &hub, &hub, "hub", "person", "Script", "products:use").await;
    let before = rows(&hub.pool).await;

    let bearer = format!("Bearer {token}");
    let headers = [("authorization", bearer.as_str())];
    for (method, path, body) in [
        ("GET", "/v1/account/deletion", Value::Null),
        ("POST", "/v1/account/delete", agreeing(&["luuk"])),
    ] {
        let answer = polder_testing::send(&hub.router, method, path, &headers, body.clone()).await;
        assert_code(&answer, "session_required");
        let answer = Browser::default().send(&hub, method, path, body).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{}", answer.body);
    }

    // Too few, too many and another one.
    for names in [&[][..], &["acme", "luuk"], &["acme"]] {
        let path = "/v1/account/delete";
        let answer = luuk.send(&hub, "POST", path, agreeing(names)).await;
        assert_code(&answer, "deletion_changed");
    }
    assert!(luuk.is_in(&hub).await);
    // Only the use of the token is new.
    let after = rows(&hub.pool).await;
    let changed: Vec<_> = before.difference(&after).collect();
    assert!(
        changed.iter().all(|(table, _)| table == "tokens"),
        "{changed:?}"
    );
}

#[sqlx::test(migrations = false)]
async fn the_only_admin_names_another_one_first(pool: PgPool) {
    let (hub, work, noor, luuk) = world(&pool).await;
    let preview = noor.get(&hub, "/v1/account/deletion").await;
    assert_eq!(
        preview,
        json!({ "organisations": [outcome("acme", false, true)] })
    );
    let path = "/v1/account/delete";
    let answer = noor.send(&hub, "POST", path, agreeing(&[])).await;
    assert_code(&answer, "last_account");
    assert!(noor.is_in(&hub).await);
    assert_eq!(
        hub.text("SELECT count(*)::text FROM people WHERE deleted_at IS NOT NULL")
            .await,
        "0"
    );

    let role = json!({ "role": "admin" });
    noor.ok(&hub, "PUT", "/v1/people/luuk/role", role).await;
    let answer = noor.send(&hub, "POST", path, agreeing(&[])).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.body);

    // Luuk and both organisations stay.
    assert!(luuk.is_in(&hub).await);
    check(&work, &hub.address()).await.unwrap();
    assert!(luuk.is_in(&work).await);
    assert!(!noor.is_in(&work).await);
    assert_eq!(
        work.text("SELECT count(*)::text FROM organisations").await,
        "2"
    );
}

#[sqlx::test(migrations = false)]
async fn the_last_organisation_goes_and_hub_can_be_set_up_again(pool: PgPool) {
    let hub = Server::hub(&pool).await;
    let work = Server::product(&pool, &WORK, 4001, &hub).await;
    let luuk = Browser::default();
    luuk.set_up(&hub, "luuk").await;
    luuk.sign_in(&work, &hub).await;

    let path = "/v1/account/delete";
    let answer = luuk.send(&hub, "POST", path, agreeing(&["acme"])).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.body);
    // Nobody is left in Hub, and Work still hears of it.
    check(&work, &hub.address()).await.unwrap();
    assert!(!luuk.is_in(&work).await);
    for server in [&hub, &work] {
        let found = naming(rows(&server.pool).await, &["luuk", "acme"], &[]);
        assert_eq!(found, []);
    }

    let setup = Browser::default().get(&hub, "/v1/setup").await;
    assert_eq!(setup["needed"], true, "{setup}");
}
