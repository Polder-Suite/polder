//! Deleting an account or an organisation, in Work.
#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_testing::{Api, LEAVER};
use polder_work::PRODUCT;
use serde_json::{Value, json};
use sqlx::PgPool;

/// Typed by someone, so it stays.
const TYPED: &str = "Pair with luuk";

async fn ok(api: &Api, token: &str, method: &str, path: &str, body: Value) -> Value {
    let any: &[_] = match method {
        "PATCH" => &[("if-match", "*")],
        _ => &[],
    };
    let answer = api.send(token, method, path, any, body).await;
    assert!(answer.status.is_success(), "{path}: {}", answer.body);
    answer.body
}

async fn once(api: &Api, token: &str, key: &str, body: Value) -> polder_testing::Answer {
    let headers = [("idempotency-key", key)];
    api.send(token, "POST", "/v1/items", &headers, body).await
}

/// A project that Noor and Luuk both worked in.
async fn work(pool: PgPool) -> (Api, String) {
    let api = Api::new(&PRODUCT, pool).await;
    let luuk = api.add_leaver(&PRODUCT).await;
    let project = json!({ "name": "Payments" });
    ok(&api, &api.noor, "PUT", "/v1/projects/PAY", project).await;

    let first = json!({ "project": "PAY", "title": TYPED, "assignee": "luuk" });
    let answer = once(&api, &api.noor, "of-noor", first).await;
    assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);
    let second = json!({ "project": "PAY", "title": "Check currency codes" });
    let answer = once(&api, &luuk, "of-luuk", second).await;
    assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);

    let comment = json!({ "text": "On it" });
    ok(&api, &luuk, "POST", "/v1/items/PAY-2/comments", comment).await;
    for assignee in [json!("luuk"), json!("eva"), json!("luuk")] {
        let change = json!({ "assignee": assignee });
        ok(&api, &api.noor, "PATCH", "/v1/items/PAY-2", change).await;
    }
    let status = json!({ "status": "In progress" });
    ok(&api, &luuk, "POST", "/v1/items/PAY-2/move", status).await;
    (api, luuk)
}

#[sqlx::test(migrations = false)]
async fn the_work_stays_and_the_person_is_not_named_anymore(pool: PgPool) {
    let (api, luuk) = work(pool).await;
    api.delete_account(&PRODUCT, LEAVER).await;

    assert_eq!(api.naming_the_leaver(&[TYPED]).await, []);
    let item = api.get("/v1/items/PAY-2").await.body;
    assert_eq!(item["assignee"], "deleted-person");
    assert_eq!(api.get("/v1/items/PAY-1").await.body["title"], TYPED);
    let comments = api.get("/v1/items/PAY-2/comments").await.body;
    assert_eq!(comments["items"][0]["person"], "deleted-person");
    assert_eq!(comments["items"][0]["text"], "On it");
    let history = api.get("/v1/items/PAY-2/history").await.body;
    assert_eq!(history["items"][0]["person"], "deleted-person");
    assert_eq!(
        history["items"][2]["changes"]["assignee"]["to"],
        "deleted-person"
    );
    assert_eq!(history["items"][3]["changes"]["assignee"]["to"], "eva");

    let people = api.get("/v1/people").await.body["items"].clone();
    let gone = people
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["deleted"] == true);
    let gone = gone.unwrap();
    assert_eq!(gone["key"], "deleted-person");
    assert_eq!(gone["name"], "Deleted person");
    assert_eq!(gone["email"], Value::Null);
    assert_eq!(gone["sign_in"], "none");

    // Their token ended, and nobody takes their place under that key.
    let refused = api.send(&luuk, "GET", "/v1/items", &[], Value::Null).await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    let body = json!({ "name": "Somebody" });
    let refused = api.put("/v1/people/deleted-person", body).await;
    assert_eq!(refused.body["code"], "person_deleted");

    // The answer to Noor named Luuk, so it is not given again, and nothing is made twice.
    let first = json!({ "project": "PAY", "title": TYPED, "assignee": "luuk" });
    let again = once(&api, &api.noor, "of-noor", first).await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.body);
    assert_eq!(again.body["code"], "answer_not_available");
    let items = api.get("/v1/items").await.body;
    assert_eq!(items["items"].as_array().unwrap().len(), 2);

    // Doing it again changes nothing.
    let before = api.rows().await;
    api.delete_account(&PRODUCT, LEAVER).await;
    assert_eq!(api.rows().await, before);
}

#[sqlx::test(migrations = false)]
async fn a_second_deleted_person_gets_another_key_and_nobody_else_changes(pool: PgPool) {
    let (api, _) = work(pool).await;
    let others = |rows: std::collections::BTreeSet<(String, String)>| {
        rows.into_iter()
            .filter(|(_, row)| row.contains("org_2"))
            .collect::<Vec<_>>()
    };
    let before = others(api.rows().await);
    api.delete_account(&PRODUCT, LEAVER).await;
    api.delete_account(&PRODUCT, "per_org_1_eva").await;
    assert_eq!(others(api.rows().await), before);
    let history = api.get("/v1/items/PAY-2/history").await.body;
    assert_eq!(
        history["items"][3]["changes"]["assignee"]["to"],
        "deleted-person-2"
    );
    assert_eq!(api.get("/v1/session").await.body["person"]["name"], "noor");
}

#[sqlx::test(migrations = false)]
async fn a_deleted_organisation_leaves_nothing_and_the_other_one_stays(pool: PgPool) {
    let (api, _) = work(pool).await;
    let before = api.rows().await;
    api.delete_organisation(&PRODUCT, "org_1").await;
    let after = api.rows().await;
    assert!(after.is_subset(&before));
    assert_eq!(polder_testing::naming(after.clone(), &["org_1"], &[]), []);
    let others = polder_testing::naming(before, &["org_2"], &[]);
    assert!(!others.is_empty());
    assert!(others.iter().all(|row| after.contains(row)));
    // Doing it again is fine.
    api.delete_organisation(&PRODUCT, "org_1").await;
}
