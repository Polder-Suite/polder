//! An installation from before organisations keeps its data.
#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_catalog::PRODUCT;
use polder_testing::{Api, OLD_TOKEN, assert_organisation_kept, before_organisations};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn read(api: &Api, path: &str) -> Value {
    let answer = api.send(OLD_TOKEN, "GET", path, &[], Value::Null).await;
    assert_eq!(answer.status, StatusCode::OK, "{path}: {}", answer.body);
    answer.body
}

#[sqlx::test(migrations = false)]
async fn what_was_there_before_organisations_stays_and_works(pool: PgPool) {
    before_organisations(
        &pool,
        &PRODUCT,
        2002,
        "INSERT INTO teams (workspace_id, key, name, members)
             VALUES ('wsp_old', 'orders', 'Orders', '{noor}');
         INSERT INTO items (workspace_id, key, by_hand, name, owner, kind) VALUES
             ('wsp_old', 'web', true, 'Web shop', 'orders', 'service'),
             ('wsp_old', 'db', false, NULL, NULL, NULL);
         INSERT INTO item_sources (workspace_id, source, item, name, kind, seen_at)
             VALUES ('wsp_old', 'aws', 'db', 'db-prod', 'database', now());
         INSERT INTO relations (workspace_id, item, type, target, known_from, source)
             VALUES ('wsp_old', 'web', 'needs', 'db', 'declared', '');
         INSERT INTO changes (id, workspace_id, service, at, title)
             VALUES ('chg_old', 'wsp_old', 'web', now(), 'Release');",
    )
    .await;

    let api = Api::new(&PRODUCT, pool).await;
    assert_organisation_kept(&PRODUCT, &api).await;
    let web = read(&api, "/v1/items/web").await;
    assert_eq!(web["owner"], "orders");
    assert_eq!(web["relations"][0]["item"], "db");
    assert_eq!(read(&api, "/v1/items/db").await["name"], "db-prod");
    let changes = read(&api, "/v1/changes").await;
    assert_eq!(changes["items"][0]["title"], "Release");
    // All of it is in general.
    assert_eq!(web["workspace"], "general");
    assert_eq!(changes["items"][0]["workspace"], "general");
    let general = read(&api, "/v1/items?workspace=general").await;
    assert_eq!(general["items"].as_array().unwrap().len(), 2);

    let body = json!({ "name": "Cache", "owner": "orders" });
    let made = api
        .send(OLD_TOKEN, "PUT", "/v1/items/cache", &[], body)
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
}

/// The database from before this version, with a relation across workspaces.
#[sqlx::test(migrations = false)]
async fn relations_across_workspaces_are_removed(pool: PgPool) {
    let mut core = sqlx::migrate!("../../crates/polder-core/migrations");
    core.set_ignore_missing(true);
    core.run_to(6, &pool).await.unwrap();
    let mut own = (PRODUCT.migrations)();
    own.set_ignore_missing(true);
    // In the order in which a product migrates.
    own.run_to(2002, &pool).await.unwrap();
    core.run(&pool).await.unwrap();
    own.run_to(2004, &pool).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO organisations (id, name) VALUES ('org_x', 'x');
         INSERT INTO workspaces (id, organisation_id, key, name) VALUES
             ('wsk_a', 'org_x', 'a', 'A'), ('wsk_b', 'org_x', 'b', 'B');
         INSERT INTO items (organisation_id, key, by_hand, workspace_id) VALUES
             ('org_x', 'web', true, 'wsk_a'), ('org_x', 'db', true, 'wsk_a'),
             ('org_x', 'far', true, 'wsk_b');
         INSERT INTO relations (organisation_id, item, type, target, known_from, source) VALUES
             ('org_x', 'web', 'needs', 'db', 'declared', ''),
             ('org_x', 'web', 'needs', 'far', 'declared', ''),
             ('org_x', 'far', 'needs', 'db', 'traffic', 'mesh');",
    )
    .execute(&pool)
    .await
    .unwrap();

    let api = Api::new(&PRODUCT, pool).await;
    let left: Vec<String> =
        sqlx::query_scalar("SELECT item || ' ' || target FROM relations ORDER BY 1")
            .fetch_all(&api.pool)
            .await
            .unwrap();
    assert_eq!(left, ["web db"]);
    let items: i64 = sqlx::query_scalar("SELECT count(*) FROM items")
        .fetch_one(&api.pool)
        .await
        .unwrap();
    assert_eq!(items, 3);
}
