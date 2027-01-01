//! Deleting an account or an organisation, in Catalog.
#![allow(clippy::unwrap_used)]

use polder_catalog::PRODUCT;
use polder_testing::{Api, LEAVER};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn ok(api: &Api, token: &str, method: &str, path: &str, body: Value) {
    let answer = api.send(token, method, path, &[], body).await;
    assert!(answer.status.is_success(), "{path}: {}", answer.body);
}

/// A team with Noor and Luuk, and a service of it that Luuk saved.
async fn catalog(pool: PgPool) -> Api {
    let api = Api::new(&PRODUCT, pool).await;
    let luuk = api.add_leaver(&PRODUCT).await;
    let team = json!({ "name": "Orders", "members": ["noor", "luuk"] });
    ok(&api, &luuk, "PUT", "/v1/teams/orders", team).await;
    let service = json!({ "name": "Checkout", "owner": "orders" });
    ok(&api, &luuk, "PUT", "/v1/services/checkout", service).await;
    let database = json!({ "kind": "database" });
    ok(&api, &api.noor, "PUT", "/v1/items/orders-db", database).await;
    let needs = json!({ "relations": [{ "type": "stored_in", "item": "orders-db" }] });
    ok(&api, &luuk, "PUT", "/v1/items/checkout/relations", needs).await;
    let release = json!({ "title": "Release 213" });
    ok(
        &api,
        &luuk,
        "POST",
        "/v1/services/checkout/changes",
        release,
    )
    .await;
    api
}

#[sqlx::test(migrations = false)]
async fn a_team_keeps_its_place_without_the_name(pool: PgPool) {
    let api = catalog(pool).await;
    api.delete_account(&PRODUCT, LEAVER).await;

    assert_eq!(api.naming_the_leaver(&[]).await, []);
    let teams = api.get("/v1/teams").await.body;
    assert_eq!(
        teams["items"][0]["members"],
        json!(["noor", "deleted-person"])
    );
    let service = api.get("/v1/services/checkout").await.body;
    assert_eq!(service["owner"], "orders");
}

#[sqlx::test(migrations = false)]
async fn a_deleted_organisation_leaves_nothing(pool: PgPool) {
    let api = catalog(pool).await;
    let before = api.rows().await;
    api.delete_organisation(&PRODUCT, "org_1").await;
    let after = api.rows().await;
    assert!(after.is_subset(&before));
    assert_eq!(polder_testing::naming(after.clone(), &["org_1"], &[]), []);
    assert!(polder_testing::naming(after, &["org_2"], &[]).len() > 2);
}
