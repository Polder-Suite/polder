//! Anybody can make an organisation in Hub, and each one stays by itself.

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    fake_github::id_of,
    product::{CATALOG, DOCS, ON_CALL, WORK},
    world::{Browser, Server, assert_code},
};

/// Noor set up Hub in "acme" and signed in to Work. Hub lets anybody sign up.
async fn world(pool: &PgPool) -> (Server, Server, Browser) {
    let mut hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    hub.open_sign_up().await;
    (hub, work, noor)
}

/// Someone who signed up, in their own browser. The organisation gets their login as name.
async fn signed_up(hub: &Server, login: &str) -> Browser {
    let browser = Browser::default();
    let answer = browser.sign_up(hub, login).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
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
    let hub = Server::hub(&pool).await;
    let eva = Browser::default();
    assert_code(&eva.sign_up(&hub, "eva").await, "sign_up_closed");
    let setup = eva.get(&hub, "/v1/setup").await;
    assert_eq!(
        setup,
        json!({ "needed": true, "sign_up": false, "provider": { "kind": "github", "name": "GitHub" } })
    );
    assert!(!hub.code.is_empty());
    assert_eq!(
        hub.text("SELECT count(*)::text FROM organisations").await,
        "0"
    );
}

#[sqlx::test(migrations = false)]
async fn the_very_first_person_signs_up_and_opens_every_product(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let eva = Browser::default();
    let setup = eva.get(&hub, "/v1/setup").await;
    assert_eq!(
        setup,
        json!({ "needed": false, "sign_up": true, "provider": { "kind": "github", "name": "GitHub" } })
    );
    assert_eq!(hub.code, "");
    let start = json!({ "setup": { "code": "x", "organisation": "a" } });
    let answer = eva.send(&hub, "POST", "/v1/login/start", start).await;
    assert_code(&answer, "already_set_up");

    let answer = eva.sign_up(&hub, "Globex").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    let products = eva.get(&hub, "/v1/products").await;
    let expected = [
        ("on-call", "On-call", 4000),
        ("catalog", "Catalog", 4002),
        ("work", "Work", 4001),
        ("docs", "Docs", 4003),
    ]
    .map(|(id, name, port)| {
        json!({ "id": id, "name": name, "address": format!("http://127.0.0.1:{port}") })
    });
    assert_eq!(products, json!({ "items": expected, "next_cursor": null }));

    for (product, port) in [
        (&ON_CALL, 4000),
        (&WORK, 4001),
        (&CATALOG, 4002),
        (&DOCS, 4003),
    ] {
        let server = Server::product(&pool, product, port, &hub).await;
        let answer = eva.sign_in(&server, &hub).await;
        let session = &answer.body["session"];
        assert_eq!(session["organisation"]["name"], "Globex", "{}", answer.body);
        assert_eq!(session["permissions"], json!(product.permissions));
    }
}

#[sqlx::test(migrations = false)]
async fn a_new_organisation_uses_the_products(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let eva = signed_up(&hub, "eva").await;
    let products = eva.get(&hub, "/v1/products").await;
    assert_eq!(products, noor.get(&hub, "/v1/products").await);

    let answer = eva.sign_in(&work, &hub).await;
    let session = &answer.body["session"];
    assert_eq!(session["organisation"]["name"], "eva", "{}", answer.body);
    assert_eq!(session["permissions"], json!(WORK.permissions));
    assert_eq!(keys(&eva.get(&work, "/v1/people").await), ["eva"]);
    assert_eq!(keys(&noor.get(&work, "/v1/people").await), ["noor"]);
    assert_eq!(keys(&eva.get(&work, "/v1/hub/people").await), ["eva"]);
    assert_eq!(keys(&noor.get(&work, "/v1/hub/people").await), ["noor"]);

    // Whoever she invites is a member.
    let tom = eva.invite(&hub, "tom", "member").await;
    let answer = tom.sign_in(&work, &hub).await;
    let session = &answer.body["session"];
    assert_eq!(session["organisation"]["name"], "eva", "{}", answer.body);
    let mut of_a_member = WORK.permissions.to_vec();
    of_a_member.retain(|permission| *permission != "accounts:write");
    assert_eq!(session["permissions"], json!(of_a_member));
    assert_eq!(keys(&eva.get(&work, "/v1/people").await), ["eva", "tom"]);
    assert_eq!(keys(&noor.get(&work, "/v1/people").await), ["noor"]);
    assert_eq!(keys(&eva.get(&hub, "/v1/people").await), ["eva", "tom"]);
    assert_eq!(hub_organisations(&work).await, "2");
}

async fn hub_organisations(product: &Server) -> String {
    product
        .text("SELECT count(*)::text FROM hub_organisations")
        .await
}

#[sqlx::test(migrations = false)]
async fn the_same_key_in_two_organisations_is_two_people(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    // Another account at GitHub, with the login that "noor" had before.
    let other = Browser::default();
    let answer = other.sign_up_as(&hub, 2, "noor", json!({})).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    let answer = other.sign_in(&work, &hub).await;
    assert_eq!(answer.body["session"]["person"]["key"], "noor");
    assert_eq!(answer.body["session"]["organisation"]["name"], "noor");
    assert_eq!(
        noor.get(&work, "/v1/session").await["organisation"]["name"],
        "acme"
    );
}

#[sqlx::test(migrations = false)]
async fn a_organisation_with_the_same_name_is_not_taken_over(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    // Made on the server of the product, for scripts.
    work.sql(
        "INSERT INTO organisations (id, name) VALUES ('org_scripts', 'Globex');
         INSERT INTO people (id, organisation_id, key, name)
         VALUES ('per_secret', 'org_scripts', 'secret', 'Secret');",
    )
    .await;
    let eva = signed_up(&hub, "Globex").await;
    let (first, second) = tokio::join!(eva.sign_in(&work, &hub), async {
        let tom = eva.invite(&hub, "tom", "member").await;
        tom.sign_in(&work, &hub).await
    });
    for answer in [first, second] {
        let organisation = &answer.body["session"]["organisation"]["name"];
        assert_eq!(organisation, "Globex 2", "{}", answer.body);
    }
    assert!(!keys(&eva.get(&work, "/v1/people").await).contains(&"secret"));
    assert_eq!(hub_organisations(&work).await, "2");
    assert_eq!(keys(&noor.get(&work, "/v1/people").await), ["noor"]);
}

#[sqlx::test(migrations = false)]
async fn another_organisation_cannot_decide_about_this_one(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    let eva = signed_up(&hub, "eva").await;
    eva.sign_in(&work, &hub).await;

    // Nobody connects someone of another organisation.
    let subject = noor.subject(&work, "noor").await;
    let path = format!("/v1/hub/people/{subject}");
    let body = json!({ "same_as": "eva" });
    let answer = eva.send(&work, "PUT", &path, body).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.body);
    assert_eq!(keys(&eva.get(&work, "/v1/people").await), ["eva"]);
}

/// Comes back from GitHub as someone new, and gets what the form needs.
async fn without_account(hub: &Server, browser: &Browser, login: &str) -> Value {
    let answer = browser.github(hub, id_of(login), login, json!({})).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    answer.body["organisation_needed"].clone()
}

async fn count(hub: &Server) -> String {
    let sql = "SELECT (SELECT count(*) FROM organisations) || ' ' ||
        (SELECT count(*) FROM people) || ' ' || (SELECT count(*) FROM linked_accounts)";
    hub.text(sql).await
}

#[sqlx::test(migrations = false)]
async fn someone_new_names_their_organisation_before_anything_is_made(pool: PgPool) {
    let (hub, _work, _noor) = world(&pool).await;
    let eva = Browser::default();
    let needed = without_account(&hub, &eva, "Eva").await;
    assert_eq!(needed["suggested_name"], "Eva");
    assert!(!eva.is_in(&hub).await);
    assert_eq!(count(&hub).await, "1 1 1");

    // A name that cannot be used can be corrected.
    for (name, code) in [("  ", "invalid_request"), (" ACME ", "name_taken")] {
        let answer = eva.name_organisation(&hub, &needed, name).await;
        assert_code(&answer, code);
        assert_eq!(count(&hub).await, "1 1 1");
    }

    let answer = eva.name_organisation(&hub, &needed, " Globex ").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["organisation"]["name"], "Globex");
    assert_eq!(answer.body["is_new"], true);
    assert_eq!(answer.body["return_to"], "/");
    assert!(eva.is_in(&hub).await);
    assert_eq!(count(&hub).await, "2 2 2");

    // It works once.
    let again = eva.name_organisation(&hub, &needed, "Initech").await;
    assert_eq!(again.status, StatusCode::BAD_REQUEST, "{}", again.body);
    assert_eq!(count(&hub).await, "2 2 2");
    // And the next time there is no form.
    let answer = eva.github(&hub, id_of("Eva"), "Eva", json!({})).await;
    assert_eq!(
        answer.body["organisation"]["name"], "Globex",
        "{}",
        answer.body
    );
}

#[sqlx::test(migrations = false)]
async fn the_form_works_only_in_the_browser_that_came_back_and_while_sign_up_is_open(pool: PgPool) {
    let (mut hub, _work, _noor) = world(&pool).await;
    let eva = Browser::default();
    let needed = without_account(&hub, &eva, "eva").await;

    let other = Browser::default();
    let answer = other.name_organisation(&hub, &needed, "Globex").await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{}", answer.body);
    assert!(!other.is_in(&hub).await);

    hub.close_sign_up().await;
    let answer = eva.name_organisation(&hub, &needed, "Globex").await;
    assert_code(&answer, "sign_up_closed");
    assert_eq!(count(&hub).await, "1 1 1");
}

#[sqlx::test(migrations = false)]
async fn two_forms_of_one_person_make_one_organisation(pool: PgPool) {
    let (hub, _work, _noor) = world(&pool).await;
    let eva = Browser::default();
    let first = without_account(&hub, &eva, "eva").await;
    let second = without_account(&hub, &eva, "eva").await;
    let answer = eva.name_organisation(&hub, &first, "Globex").await;
    assert_eq!(answer.body["is_new"], true, "{}", answer.body);
    let answer = eva.name_organisation(&hub, &second, "Initech").await;
    assert_eq!(answer.body["is_new"], false, "{}", answer.body);
    assert_eq!(answer.body["organisation"]["name"], "Globex");
    assert_eq!(count(&hub).await, "2 2 2");
}
