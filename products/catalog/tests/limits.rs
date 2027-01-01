//! Text that people and sources send has an end.
#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_catalog::PRODUCT;
use polder_testing::{Answer, Api};
use serde_json::{Value, json};
use sqlx::PgPool;

fn assert_saved(answer: &Answer) {
    assert!(answer.status.is_success(), "{}", answer.body);
}

fn assert_refused(answer: &Answer, title: &str) {
    assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{}", answer.body);
    assert_eq!(answer.body["code"], "invalid_request");
    assert_eq!(answer.body["title"], title);
}

#[sqlx::test(migrations = false)]
async fn a_team_has_a_name_that_fits(pool: PgPool) {
    let api = Api::new(&PRODUCT, pool).await;
    let save = async |name: &str| {
        let body = json!({ "name": name });
        api.put("/v1/teams/orders", body).await
    };
    let saved = save(&format!("  {} ", "é".repeat(100))).await;
    assert_saved(&saved);
    assert_eq!(saved.body["name"], "é".repeat(100));
    for name in ["  ", &"x".repeat(101)] {
        assert_refused(&save(name).await, "The name is empty or too long");
    }
    let teams = api.get("/v1/teams").await.body;
    assert_eq!(teams["items"][0]["name"], "é".repeat(100));
}

#[sqlx::test(migrations = false)]
async fn an_item_has_a_name_and_description_that_fit(pool: PgPool) {
    let api = Api::new(&PRODUCT, pool).await;
    let fits = json!({ "name": "é".repeat(100), "description": "é".repeat(10_000) });
    let long_name = json!({ "name": "x".repeat(101) });
    let long_description = json!({ "description": "x".repeat(10_001) });
    for path in ["/v1/items/web", "/v1/services/web"] {
        assert_saved(&api.put(path, fits.clone()).await);
        let refused = api.put(path, long_name.clone()).await;
        assert_refused(&refused, "The name is empty or too long");
        let refused = api.put(path, long_description.clone()).await;
        assert_refused(&refused, "The description is too long");
        assert_eq!(api.get(path).await.body["name"], fits["name"]);
    }
    for (path, list) in [
        ("/v1/sources/aws/items", "items"),
        ("/v1/sources/aws/services", "services"),
    ] {
        let sync = async |mut item: Value| {
            item["key"] = json!("db");
            api.put(path, json!({ list: [item] })).await
        };
        assert_saved(&sync(fits.clone()).await);
        // One long text must not stop everything else of the source, so it is cut.
        assert_saved(&sync(long_name.clone()).await);
        let item = api.get("/v1/items/db").await.body;
        assert_eq!(item["name"], "x".repeat(100));
        assert_saved(&sync(long_description.clone()).await);
        let item = api.get("/v1/items/db").await.body;
        assert_eq!(item["description"], "x".repeat(10_000));
    }
    for tool in ["register_item", "register_service"] {
        let new = json!({ "key": "web", "name": "x".repeat(101) });
        let (is_error, body) = api.tool(&api.agent, tool, new).await;
        assert!(is_error, "{body}");
        assert_eq!(body["title"], "The name is empty or too long");
    }
}

#[sqlx::test(migrations = false)]
async fn an_empty_name_of_an_item_is_left_out(pool: PgPool) {
    let api = Api::new(&PRODUCT, pool).await;
    let saved = api.put("/v1/items/web", json!({ "name": " " })).await;
    assert_saved(&saved);
    assert_eq!(saved.body["name"], "web");
    let seen = json!({ "items": [{ "key": "web", "name": "web-prod-1" }] });
    assert_saved(&api.put("/v1/sources/aws/items", seen).await);
    let web = api.get("/v1/items/web").await.body;
    assert_eq!(web["name"], "web-prod-1");
    assert_eq!(web["set_by_hand"]["name"], Value::Null);
}

#[sqlx::test(migrations = false)]
async fn a_change_has_text_that_fits(pool: PgPool) {
    let api = Api::new(&PRODUCT, pool).await;
    assert_saved(&api.put("/v1/services/web", json!({})).await);
    let add = async |path: &str, body: &Value| api.post(&api.service, path, body.clone()).await;
    let fits = json!({
        "title": "é".repeat(1000), "version": "v".repeat(200), "url": "u".repeat(2000),
    });
    for path in ["/v1/items/web/changes", "/v1/services/web/changes"] {
        assert_saved(&add(path, &fits).await);
        for (field, most) in [("title", 1000), ("version", 200), ("url", 2000)] {
            let mut body = json!({ "title": "Release" });
            body[field] = json!("x".repeat(most + 1));
            let refused = add(path, &body).await;
            assert_refused(&refused, &format!("The {field} is too long"));
            // What does not exist is still said first.
            let ghost = add(&path.replace("web", "ghost"), &body).await;
            assert_eq!(ghost.status, StatusCode::NOT_FOUND, "{}", ghost.body);
        }
    }
    let changes = api.get("/v1/changes").await.body;
    assert_eq!(changes["items"].as_array().unwrap().len(), 2);
}

#[sqlx::test(migrations = false)]
async fn what_was_too_long_before_the_limits_is_made_to_fit(pool: PgPool) {
    let api = Api::new(&PRODUCT, pool).await;
    for (path, body) in [
        ("/v1/teams/long", json!({ "name": "x" })),
        ("/v1/teams/empty", json!({ "name": "x" })),
        ("/v1/items/long", json!({})),
        ("/v1/items/empty", json!({})),
        (
            "/v1/sources/aws/items",
            json!({ "items": [{ "key": "long" }, { "key": "empty" }] }),
        ),
    ] {
        assert_saved(&api.put(path, body).await);
    }
    let change = json!({ "title": "x" });
    let path = "/v1/items/long/changes";
    assert_saved(&api.post(&api.service, path, change).await);

    // As it was before the limits, with text that did not have to fit.
    sqlx::raw_sql(
        "ALTER TABLE teams DROP CONSTRAINT teams_name_length;
         ALTER TABLE items DROP CONSTRAINT items_name_length,
            DROP CONSTRAINT items_description_length;
         ALTER TABLE item_sources DROP CONSTRAINT item_sources_name_length,
            DROP CONSTRAINT item_sources_description_length;
         ALTER TABLE changes DROP CONSTRAINT changes_title_length,
            DROP CONSTRAINT changes_version_length, DROP CONSTRAINT changes_url_length;
         UPDATE teams SET name = CASE key WHEN 'long' THEN repeat('é', 5000) ELSE ' ' END;
         UPDATE items SET name = CASE key WHEN 'long' THEN repeat('é', 5000) ELSE '' END,
            description = repeat('é', 50000);
         UPDATE item_sources SET name = CASE item WHEN 'long' THEN repeat('é', 5000) ELSE '' END,
            description = repeat('é', 50000);
         UPDATE changes SET title = repeat('é', 5000), version = repeat('é', 5000),
            url = repeat('é', 5000);",
    )
    .execute(&api.pool)
    .await
    .unwrap();
    sqlx::raw_sql(include_str!("../migrations/2006_text_limits.sql"))
        .execute(&api.pool)
        .await
        .unwrap();

    let teams: Vec<(String, String)> = sqlx::query_as("SELECT key, name FROM teams ORDER BY key")
        .fetch_all(&api.pool)
        .await
        .unwrap();
    let expected = [("empty", "empty".to_owned()), ("long", "é".repeat(100))];
    assert_eq!(teams, expected.map(|(key, name)| (key.to_owned(), name)));
    for sql in [
        "SELECT name, description FROM items ORDER BY key",
        "SELECT name, description FROM item_sources ORDER BY item",
    ] {
        let found: Vec<(Option<String>, String)> =
            sqlx::query_as(sql).fetch_all(&api.pool).await.unwrap();
        let text = "é".repeat(10_000);
        let expected = [(None, text.clone()), (Some("é".repeat(100)), text)];
        assert_eq!(found, expected, "{sql}");
    }
    let change: (String, String, Option<String>) =
        sqlx::query_as("SELECT title, version, url FROM changes")
            .fetch_one(&api.pool)
            .await
            .unwrap();
    assert_eq!(change, ("é".repeat(1000), "é".repeat(200), None));

    // The database refuses it from now on, for code that forgets to ask.
    for sql in [
        "UPDATE teams SET name = repeat('x', 101)",
        "UPDATE teams SET name = ''",
        "UPDATE items SET name = repeat('x', 101)",
        "UPDATE items SET description = repeat('x', 10001)",
        "UPDATE item_sources SET name = repeat('x', 101)",
        "UPDATE item_sources SET description = repeat('x', 10001)",
        "UPDATE changes SET title = repeat('x', 1001)",
        "UPDATE changes SET version = repeat('x', 201)",
        "UPDATE changes SET url = repeat('x', 2001)",
    ] {
        assert!(sqlx::query(sql).execute(&api.pool).await.is_err(), "{sql}");
    }
}
