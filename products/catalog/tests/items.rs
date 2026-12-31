#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_catalog::PRODUCT;
use polder_core::auth::ActorKind;
use polder_testing::{Api, before_organisations, token};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn catalog(pool: PgPool) -> Api {
    let api = Api::new(&PRODUCT, pool).await;
    for team in ["orders", "storefront"] {
        let body = json!({ "name": team, "members": ["noor"] });
        ok(&api, &format!("/v1/teams/{team}"), body).await;
    }
    api
}

async fn ok(api: &Api, path: &str, body: Value) -> Value {
    let answer = api.put(path, body).await;
    assert_eq!(answer.status, StatusCode::OK, "{path}: {}", answer.body);
    answer.body
}

async fn item(api: &Api, key: &str, body: Value) -> Value {
    ok(api, &format!("/v1/items/{key}"), body).await
}

async fn read(api: &Api, path: &str) -> Value {
    let answer = api.get(path).await;
    assert_eq!(answer.status, StatusCode::OK, "{path}: {}", answer.body);
    answer.body
}

async fn sync(api: &Api, source: &str, items: Value) -> Value {
    let path = format!("/v1/sources/{source}/items");
    ok(api, &path, json!({ "items": items })).await
}

async fn relate(api: &Api, key: &str, relations: &[(&str, &str)]) {
    let relations: Vec<Value> = relations
        .iter()
        .map(|(kind, item)| json!({ "type": kind, "item": item }))
        .collect();
    let path = format!("/v1/items/{key}/relations");
    ok(api, &path, json!({ "relations": relations })).await;
}

fn keys(body: &Value) -> Vec<&str> {
    let items = body["items"].as_array().unwrap();
    items.iter().map(|i| i["key"].as_str().unwrap()).collect()
}

async fn delete(api: &Api, token: &str, key: &str) -> (StatusCode, Value) {
    let path = format!("/v1/items/{key}");
    let answer = api.send(token, "DELETE", &path, &[], Value::Null).await;
    (answer.status, answer.body)
}

#[sqlx::test(migrations = false)]
async fn items_can_be_saved_and_filtered(pool: PgPool) {
    let api = catalog(pool).await;
    let saved = item(
        &api,
        "db-1",
        json!({
            "name": "Orders database",
            "owner": "orders",
            "kind": "database",
            "properties": { "environment": "production", "cores": 4, "backup": true },
        }),
    )
    .await;
    assert_eq!(saved["kind"], "database");
    assert_eq!(saved["lifecycle"], "live");
    assert_eq!(saved["properties"]["cores"], 4);
    item(
        &api,
        "web",
        json!({ "properties": { "environment": "test:eu" } }),
    )
    .await;
    item(
        &api,
        "old",
        json!({ "lifecycle": "retired", "kind": "server" }),
    )
    .await;
    item(
        &api,
        "soon",
        json!({ "lifecycle": "planned", "kind": "server" }),
    )
    .await;

    for (query, expected) in [
        ("", vec!["db-1", "soon", "web"]),
        ("?kind=server", vec!["soon"]),
        ("?kind=service", vec!["web"]),
        ("?owner=orders", vec!["db-1"]),
        ("?lifecycle=retired", vec!["old"]),
        ("?lifecycle=live", vec!["db-1", "web"]),
        ("?property=environment:production", vec!["db-1"]),
        // Only the first colon separates the name from the value.
        ("?property=environment:test:eu", vec!["web"]),
        ("?property=cores:4", vec!["db-1"]),
        ("?property=backup:true", vec!["db-1"]),
        ("?property=region:eu", vec![]),
        ("?q=ORDERS%20data", vec!["db-1"]),
        ("?limit=1", vec!["db-1"]),
        ("?limit=1&cursor=db-1", vec!["soon"]),
    ] {
        let list = read(&api, &format!("/v1/items{query}")).await;
        assert_eq!(keys(&list), expected, "{query}");
    }

    let first = api.get("/v1/items/db-1").await;
    let etag = first.headers["etag"].to_str().unwrap().to_owned();
    let save = |name: &'static str, etag: String| {
        let api = &api;
        async move {
            let headers = [("if-match", etag.as_str())];
            let body = json!({ "name": name });
            api.send(&api.noor, "PUT", "/v1/items/db-1", &headers, body)
                .await
                .status
        }
    };
    assert_eq!(save("First", etag.clone()).await, StatusCode::OK);
    assert_eq!(save("Second", etag).await, StatusCode::PRECONDITION_FAILED);
    // PUT stores what people set: what is left out is no longer set.
    let saved = read(&api, "/v1/items/db-1").await;
    assert_eq!(saved["kind"], "service");
    assert_eq!(saved["properties"], json!({}));
}

#[sqlx::test(migrations = false)]
async fn mistakes_with_items_are_explained(pool: PgPool) {
    let api = catalog(pool).await;
    item(&api, "web", json!({})).await;
    let many: serde_json::Map<String, Value> =
        (0..51).map(|i| (format!("p{i}"), json!(i))).collect();
    let bad = StatusCode::BAD_REQUEST;
    let source = |item: Value| json!({ "items": [{ "key": "new" }, item] });
    for (path, body, status) in [
        ("/v1/items/Web%20Shop", json!({}), bad),
        ("/v1/items/web", json!({ "kind": "robot" }), bad),
        ("/v1/items/web", json!({ "lifecycle": "dead" }), bad),
        ("/v1/items/web", json!({ "owner": "ghosts" }), bad),
        (
            "/v1/items/web",
            json!({ "properties": { "Big Name": "x" } }),
            bad,
        ),
        ("/v1/items/web", json!({ "properties": { "a": null } }), bad),
        ("/v1/items/web", json!({ "properties": { "a": [1] } }), bad),
        (
            "/v1/items/web",
            json!({ "properties": { "a": { "b": 1 } } }),
            bad,
        ),
        (
            "/v1/items/web",
            json!({ "properties": { "a": "x".repeat(1001) } }),
            bad,
        ),
        ("/v1/items/web", json!({ "properties": many }), bad),
        (
            "/v1/items/web",
            json!({ "properties": { "a": "b\u{0}" } }),
            bad,
        ),
        (
            "/v1/items/web",
            json!({ "colour": "red" }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "/v1/items/web/relations",
            json!({ "relations": [{ "type": "needs", "item": "web" }] }),
            bad,
        ),
        (
            "/v1/items/web/relations",
            json!({ "relations": [{ "type": "needs", "item": "ghost" }] }),
            bad,
        ),
        (
            "/v1/items/web/relations",
            json!({ "relations": [{ "type": "likes", "item": "web" }] }),
            bad,
        ),
        (
            "/v1/items/ghost/relations",
            json!({ "relations": [] }),
            StatusCode::NOT_FOUND,
        ),
        (
            "/v1/sources/aws/items",
            source(json!({ "key": "b", "kind": "robot" })),
            bad,
        ),
        (
            "/v1/sources/aws/items",
            source(json!({ "key": "b", "properties": { "a": [] } })),
            bad,
        ),
        (
            "/v1/sources/aws/items",
            source(json!({ "key": "b", "relations": [{ "type": "likes", "item": "new" }] })),
            bad,
        ),
        (
            "/v1/sources/aws/items",
            source(json!({ "key": "new" })),
            bad,
        ),
        ("/v1/sources/aws/items", source(json!({ "key": "B" })), bad),
    ] {
        let answer = api.put(path, body.clone()).await;
        assert_eq!(answer.status, status, "{path} {body}: {}", answer.body);
        assert!(answer.body["fix"].is_string());
    }
    // A request with a mistake saves nothing.
    assert_eq!(keys(&read(&api, "/v1/items").await), ["web"]);
    for path in [
        "/v1/items?kind=robot",
        "/v1/items?lifecycle=dead",
        "/v1/items?property=environment",
    ] {
        assert_eq!(api.get(path).await.status, bad, "{path}");
    }
    for path in ["/v1/items/ghost", "/v1/items/ghost/impact"] {
        assert_eq!(api.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
    let change = json!({ "title": "x" });
    let answer = api
        .post(&api.service, "/v1/items/ghost/changes", change)
        .await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn people_win_per_property_and_then_the_sources_in_order(pool: PgPool) {
    let api = catalog(pool).await;
    sync(
        &api,
        "beta",
        json!([{ "key": "db", "kind": "queue",
            "properties": { "region": "beta", "size": "beta", "engine": "beta" } }]),
    )
    .await;
    sync(
        &api,
        "alpha",
        json!([{ "key": "db", "kind": "database",
            "properties": { "region": "alpha", "size": "alpha" } }]),
    )
    .await;
    item(&api, "db", json!({ "properties": { "size": "hand" } })).await;
    let db = read(&api, "/v1/items/db").await;
    assert_eq!(db["kind"], "database");
    assert_eq!(
        db["properties"],
        json!({ "region": "alpha", "size": "hand", "engine": "beta" })
    );
    assert_eq!(
        db["set_by_hand"],
        json!({ "name": null, "description": null, "owner": null, "kind": null,
            "properties": { "size": "hand" }, "lifecycle": "live" })
    );

    // A source that no longer sees it gives way to one that does.
    sync(&api, "alpha", json!([])).await;
    let db = read(&api, "/v1/items/db").await;
    assert_eq!(db["kind"], "queue");
    assert_eq!(db["properties"]["region"], "beta");
    assert_eq!(db["missing"], false);

    item(&api, "db", json!({ "kind": "storage" })).await;
    assert_eq!(read(&api, "/v1/items/db").await["kind"], "storage");
}

#[sqlx::test(migrations = false)]
async fn a_sync_of_items_keeps_relations_apart_by_who_said_them(pool: PgPool) {
    let api = catalog(pool).await;
    item(&api, "shop", json!({})).await;
    let result = sync(
        &api,
        "aws",
        json!([
            { "key": "web", "owner": "ghosts", "relations": [
                { "type": "runs_on", "item": "box" },
                { "type": "needs", "item": "db" },
                { "type": "part_of", "item": "shop" },
                { "type": "stored_in", "item": "nowhere" },
                { "type": "needs", "item": "web" },
            ] },
            { "key": "box", "kind": "server" },
            { "key": "db", "kind": "database" },
        ]),
    )
    .await;
    assert_eq!(result["synced"], 3);
    assert_eq!(result["unknown_teams"], json!(["ghosts"]));
    assert_eq!(result["unknown_items"], json!(["nowhere"]));
    relate(&api, "web", &[("runs_on", "box"), ("runs_on", "box")]).await;

    let web = read(&api, "/v1/items/web").await;
    assert_eq!(
        web["relations"],
        json!([
            { "type": "needs", "item": "db", "known_from": "traffic", "source": "aws" },
            { "type": "part_of", "item": "shop", "known_from": "found", "source": "aws" },
            { "type": "runs_on", "item": "box", "known_from": "declared", "source": null },
            { "type": "runs_on", "item": "box", "known_from": "found", "source": "aws" },
        ])
    );
    let box_1 = read(&api, "/v1/items/box").await;
    assert_eq!(
        box_1["incoming"][0],
        json!({ "type": "runs_on", "item": "web", "known_from": "declared", "source": null })
    );
    let impact = read(&api, "/v1/items/box/impact").await;
    assert_eq!(impact["item"], "box");
    assert_eq!(
        impact["items"][0],
        json!({ "key": "web", "kind": "service", "workspace": "general", "depth": 1, "owner": null,
            "known_from": "declared" })
    );

    // Declaring replaces only what was declared, a sync only what the source saw.
    relate(&api, "web", &[("needs", "box")]).await;
    let web = read(&api, "/v1/items/web").await;
    assert_eq!(web["relations"].as_array().unwrap().len(), 4);
    sync(&api, "aws", json!([{ "key": "web" }])).await;
    let web = read(&api, "/v1/items/web").await;
    assert_eq!(
        web["relations"],
        json!([{ "type": "needs", "item": "box", "known_from": "declared", "source": null }])
    );
    assert_eq!(read(&api, "/v1/items/box").await["missing"], true);
}

#[sqlx::test(migrations = false)]
async fn impact_follows_parts_upwards_and_skips_retired_items(pool: PgPool) {
    let api = catalog(pool).await;
    item(&api, "cluster", json!({ "kind": "cluster" })).await;
    item(&api, "node", json!({ "kind": "server" })).await;
    for key in ["web", "app"] {
        item(&api, key, json!({})).await;
    }
    relate(&api, "node", &[("part_of", "cluster")]).await;
    relate(&api, "web", &[("runs_on", "cluster")]).await;
    relate(&api, "app", &[("needs", "web")]).await;

    let impact =
        |key: &str, direction: &str| format!("/v1/items/{key}/impact?direction={direction}");
    assert_eq!(
        keys(&read(&api, &impact("node", "up")).await),
        ["cluster", "web", "app"]
    );
    assert_eq!(
        keys(&read(&api, &impact("cluster", "up")).await),
        ["web", "app"]
    );
    assert_eq!(
        keys(&read(&api, &impact("node", "down")).await),
        Vec::<&str>::new()
    );
    assert_eq!(
        keys(&read(&api, &impact("web", "down")).await),
        ["cluster", "node"]
    );

    item(&api, "web", json!({ "lifecycle": "retired" })).await;
    assert_eq!(keys(&read(&api, &impact("node", "up")).await), ["cluster"]);
    // The retired item itself can still be asked for.
    assert_eq!(keys(&read(&api, &impact("web", "up")).await), ["app"]);
    assert_eq!(
        keys(&read(&api, "/v1/items").await),
        ["app", "cluster", "node"]
    );
}

#[sqlx::test(migrations = false)]
async fn only_a_retired_item_that_no_source_sees_can_be_deleted(pool: PgPool) {
    let api = catalog(pool).await;
    sync(&api, "aws", json!([{ "key": "old" }, { "key": "web" }])).await;
    relate(&api, "web", &[("needs", "old")]).await;
    relate(&api, "old", &[("needs", "web")]).await;
    let change = json!({ "title": "Release" });
    let answer = api
        .post(&api.service, "/v1/items/old/changes", change)
        .await;
    assert_eq!(answer.status, StatusCode::CREATED);

    let (status, body) = delete(&api, &api.noor, "old").await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::CONFLICT, &json!("not_retired"))
    );
    item(&api, "old", json!({ "lifecycle": "retired" })).await;
    let (status, body) = delete(&api, &api.noor, "old").await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::CONFLICT, &json!("still_seen"))
    );
    assert!(body["title"].as_str().unwrap().contains("aws"));

    sync(&api, "aws", json!([{ "key": "web" }])).await;
    let stale = [("if-match", "\"1\"")];
    let answer = api
        .send(&api.noor, "DELETE", "/v1/items/old", &stale, Value::Null)
        .await;
    assert_eq!(answer.status, StatusCode::PRECONDITION_FAILED);
    let (status, _) = delete(&api, &api.agent, "old").await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = delete(&api, &api.noor, "old").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(api.get("/v1/items/old").await.status, StatusCode::NOT_FOUND);
    let web = read(&api, "/v1/items/web").await;
    assert_eq!(
        (&web["relations"], &web["incoming"]),
        (&json!([]), &json!([]))
    );
    assert_eq!(read(&api, "/v1/changes").await["items"], json!([]));
    let logged: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'item.deleted' AND target = 'old'",
    )
    .fetch_one(&api.pool)
    .await
    .unwrap();
    assert_eq!(logged, 1);
    let (status, _) = delete(&api, &api.noor, "old").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn services_are_a_view_of_the_items_of_that_kind(pool: PgPool) {
    let api = catalog(pool).await;
    item(
        &api,
        "web",
        json!({ "kind": "service", "lifecycle": "planned",
            "properties": { "url": "https://example.com" } }),
    )
    .await;
    item(&api, "db", json!({ "kind": "database" })).await;
    item(&api, "gone", json!({ "lifecycle": "retired" })).await;
    item(&api, "worker", json!({})).await;
    relate(&api, "web", &[("stored_in", "db")]).await;
    relate(&api, "db", &[("needs", "worker")]).await;

    assert_eq!(keys(&read(&api, "/v1/services").await), ["web", "worker"]);
    assert_eq!(
        api.get("/v1/services/db").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api.get("/v1/services/db/impact").await.status,
        StatusCode::NOT_FOUND
    );
    let change = json!({ "title": "x" });
    let answer = api
        .post(&api.service, "/v1/services/db/changes", change)
        .await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    for (path, body) in [
        ("/v1/services/db", json!({ "name": "Mine now" })),
        ("/v1/services/db/dependencies", json!({ "depends_on": [] })),
    ] {
        let answer = api.put(path, body).await;
        assert_eq!(answer.status, StatusCode::CONFLICT, "{path}");
        assert_eq!(answer.body["code"], "other_kind");
        assert!(answer.body["fix"].is_string());
    }
    // The database is walked through, and only services are listed.
    let impact = read(&api, "/v1/services/worker/impact").await;
    assert_eq!(
        impact["items"],
        json!([{ "key": "web", "depth": 2, "workspace": "general", "owner": null, "known_from": "declared" }])
    );

    ok(&api, "/v1/services/web", json!({ "name": "Web shop" })).await;
    ok(
        &api,
        "/v1/services/web/dependencies",
        json!({ "depends_on": ["worker", "db"] }),
    )
    .await;
    let web = read(&api, "/v1/items/web").await;
    assert_eq!(web["name"], "Web shop");
    assert_eq!(web["set_by_hand"]["kind"], "service");
    assert_eq!(web["lifecycle"], "planned");
    assert_eq!(web["properties"]["url"], "https://example.com");
    ok(
        &api,
        "/v1/services/web/dependencies",
        json!({ "depends_on": [] }),
    )
    .await;
    let web = read(&api, "/v1/items/web").await;
    assert_eq!(web["relations"].as_array().unwrap().len(), 1);
    assert_eq!(web["relations"][0]["type"], "stored_in");

    // Whoever saves it as a service decides that it is one, also when a source disagrees.
    ok(&api, "/v1/services/shop", json!({ "name": "Shop" })).await;
    sync(&api, "aws", json!([{ "key": "shop", "kind": "server" }])).await;
    assert_eq!(read(&api, "/v1/services/shop").await["name"], "Shop");
    assert_eq!(read(&api, "/v1/items/shop").await["kind"], "service");

    // A sync of services says that each one is a service, and replaces what the
    // same source said as items.
    sync(
        &api,
        "mesh",
        json!([{ "key": "cache", "kind": "queue", "properties": { "a": "b" } }]),
    )
    .await;
    ok(
        &api,
        "/v1/sources/mesh/services",
        json!({ "services": [{ "key": "cache" }] }),
    )
    .await;
    let cache = read(&api, "/v1/items/cache").await;
    assert_eq!(
        (&cache["kind"], &cache["properties"]),
        (&json!("service"), &json!({}))
    );
}

#[sqlx::test(migrations = false)]
async fn an_agent_cannot_change_the_kind_or_retire_or_delete(pool: PgPool) {
    let api = catalog(pool).await;
    item(&api, "db", json!({ "kind": "database", "owner": "orders" })).await;
    item(&api, "old", json!({ "lifecycle": "retired" })).await;
    let same = json!({ "kind": "database", "owner": "orders" });
    for (key, body) in [
        ("db", json!({ "kind": "server", "owner": "orders" })),
        ("db", json!({ "owner": "orders" })),
        ("db", json!({ "kind": "database", "owner": "storefront" })),
        (
            "db",
            json!({ "kind": "database", "owner": "orders", "lifecycle": "retired" }),
        ),
        ("old", json!({})),
    ] {
        let path = format!("/v1/items/{key}");
        let answer = api.send(&api.agent, "PUT", &path, &[], body.clone()).await;
        assert_eq!(answer.body["code"], "agent_not_allowed", "{key} {body}");
    }
    let answer = api.send(&api.agent, "PUT", "/v1/items/db", &[], same).await;
    assert_eq!(answer.status, StatusCode::OK);
    let (status, body) = delete(&api, &api.agent, "old").await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::FORBIDDEN, &json!("agent_not_allowed"))
    );

    for arguments in [
        json!({ "key": "db", "kind": "server" }),
        json!({ "key": "db", "lifecycle": "retired" }),
        json!({ "key": "old", "lifecycle": "live" }),
    ] {
        let (is_error, body) = api.tool(&api.agent, "register_item", arguments).await;
        assert!(is_error);
        assert_eq!(body["code"], "agent_not_allowed");
    }
    let db = read(&api, "/v1/items/db").await;
    assert_eq!(
        (&db["kind"], &db["owner"]),
        (&json!("database"), &json!("orders"))
    );
    assert_eq!(read(&api, "/v1/items/old").await["lifecycle"], "retired");
}

#[sqlx::test(migrations = false)]
async fn an_agent_can_register_and_find_items(pool: PgPool) {
    let api = catalog(pool).await;
    let new = json!({ "key": "box", "kind": "server", "owner": "orders",
        "properties": { "environment": "production" } });
    let (is_error, _) = api.tool(&api.agent, "register_item", new).await;
    assert!(!is_error);
    let more = json!({ "key": "box", "name": "Big box", "properties": { "region": "eu" } });
    let (is_error, saved) = api.tool(&api.agent, "register_item", more).await;
    assert!(!is_error);
    assert_eq!(saved["kind"], "server");
    assert_eq!(saved["owner"], "orders");
    assert_eq!(saved["outside_content"]["name"], "Big box");
    assert_eq!(
        saved["outside_content"]["properties"],
        json!({ "environment": "production", "region": "eu" })
    );
    assert!(saved.get("properties").is_none());
    let (is_error, body) = api
        .tool(
            &api.agent,
            "register_item",
            json!({ "key": "box", "kind": "robot" }),
        )
        .await;
    assert!(is_error);
    assert!(body["fix"].as_str().unwrap().contains("server"));

    let filter = json!({ "kind": "server", "property": "region:eu" });
    let (_, found) = api.tool(&api.agent, "find_item", filter).await;
    assert_eq!(found["items"][0]["key"], "box");
    let (_, services) = api.tool(&api.agent, "find_service", json!({})).await;
    assert_eq!(services["items"], json!([]));

    item(&api, "web", json!({})).await;
    relate(&api, "web", &[("runs_on", "box")]).await;
    let (_, breaks) = api
        .tool(&api.agent, "what_breaks_if", json!({ "item": "box" }))
        .await;
    assert_eq!(breaks["items"][0]["key"], "web");
}

#[sqlx::test(migrations = false)]
async fn a_organisation_has_its_own_items(pool: PgPool) {
    let api = catalog(pool).await;
    item(
        &api,
        "db",
        json!({ "kind": "database", "lifecycle": "retired" }),
    )
    .await;
    item(&api, "web", json!({})).await;
    relate(&api, "web", &[("needs", "db")]).await;
    let other = token(
        &api.pool,
        "org_2",
        ActorKind::Person,
        Some("noor"),
        PRODUCT.permissions,
    )
    .await;
    let call = |method: &'static str, path: &'static str, body: Value| {
        let (api, other) = (&api, &other);
        async move { api.send(other, method, path, &[], body).await }
    };
    for path in ["/v1/items", "/v1/items?lifecycle=retired"] {
        assert_eq!(
            call("GET", path, Value::Null).await.body["items"],
            json!([])
        );
    }
    for (method, path) in [
        ("GET", "/v1/items/db"),
        ("GET", "/v1/items/db/impact"),
        ("DELETE", "/v1/items/db"),
    ] {
        let answer = call(method, path, Value::Null).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    // The same key is another item there, and cannot point to one of ours.
    call("PUT", "/v1/items/db", json!({ "lifecycle": "retired" })).await;
    call("PUT", "/v1/items/x", json!({})).await;
    let ours = json!({ "relations": [{ "type": "needs", "item": "web" }] });
    let answer = call("PUT", "/v1/items/x/relations", ours).await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST);
    let answer = call("DELETE", "/v1/items/db", Value::Null).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    let db = read(&api, "/v1/items/db").await;
    assert_eq!(db["kind"], "database");
    assert_eq!(db["incoming"][0]["item"], "web");
}

/// The database of an installation from before items, with something in it.
#[sqlx::test(migrations = false)]
async fn the_migration_keeps_what_was_there(pool: PgPool) {
    before_organisations(
        &pool,
        &PRODUCT,
        2001,
        "INSERT INTO teams (workspace_id, key, name, members)
             VALUES ('wsp_old', 'orders', 'Orders', '{}');
         INSERT INTO services (workspace_id, key, by_hand, name, owner, version) VALUES
             ('wsp_old', 'web', true, 'Web shop', 'orders', 3),
             ('wsp_old', 'db', false, NULL, NULL, 1);
         INSERT INTO service_sources (workspace_id, source, service, name, missing, seen_at)
             VALUES ('wsp_old', 'aws', 'db', 'db-prod', true, '2027-01-04T10:00:00Z');
         INSERT INTO dependencies (workspace_id, service, needs, known_from, source) VALUES
             ('wsp_old', 'web', 'db', 'declared', ''),
             ('wsp_old', 'web', 'db', 'traffic', 'mesh');
         INSERT INTO changes (id, workspace_id, service, at, title)
             VALUES ('chg_1', 'wsp_old', 'web', now(), 'Release');",
    )
    .await;

    // Runs the other migrations.
    let api = Api::new(&PRODUCT, pool).await;
    let old = token(
        &api.pool,
        "wsp_old",
        ActorKind::Service,
        None,
        PRODUCT.permissions,
    )
    .await;
    let get = |path: &'static str| {
        let (api, old) = (&api, &old);
        async move { api.send(old, "GET", path, &[], Value::Null).await }
    };
    let web = get("/v1/items/web").await;
    assert_eq!(web.headers["etag"], "\"3\"");
    let web = web.body;
    assert_eq!(web["name"], "Web shop");
    assert_eq!(web["owner"], "orders");
    assert_eq!(web["kind"], "service");
    assert_eq!(web["lifecycle"], "live");
    assert_eq!(web["properties"], json!({}));
    assert_eq!(
        web["relations"],
        json!([
            { "type": "needs", "item": "db", "known_from": "declared", "source": null },
            { "type": "needs", "item": "db", "known_from": "traffic", "source": "mesh" },
        ])
    );
    // A person added this one, so no source may change its kind later.
    assert_eq!(web["set_by_hand"]["kind"], "service");
    let db = get("/v1/services/db").await.body;
    assert_eq!(db["name"], "db-prod");
    assert_eq!(db["missing"], true);
    assert_eq!(db["sources"][0]["source"], "aws");
    assert_eq!(get("/v1/items/db").await.body["kind"], "service");
    assert_eq!(
        get("/v1/changes").await.body["items"][0]["title"],
        "Release"
    );
}

#[sqlx::test(migrations = false)]
async fn every_item_is_in_a_workspace(pool: PgPool) {
    let api = catalog(pool).await;
    api.workspace("org_1", "ops").await;
    let refused = api.put("/v1/items/db", json!({})).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.body);
    assert_eq!(refused.body["code"], "workspace_required");
    let refused = api
        .put("/v1/items/db", json!({ "workspace": "nope" }))
        .await;
    assert_eq!(refused.body["code"], "unknown_workspace");

    let db = item(
        &api,
        "db",
        json!({ "workspace": "ops", "kind": "database" }),
    )
    .await;
    assert_eq!(db["workspace"], "ops");
    let web = ok(
        &api,
        "/v1/services/web",
        json!({ "workspace": "general", "owner": "orders" }),
    )
    .await;
    assert_eq!(web["workspace"], "general");
    // Left out, it stays where it is.
    let db = item(&api, "db", json!({ "kind": "database" })).await;
    assert_eq!(db["workspace"], "ops");
    let read_back = read(&api, "/v1/items/db").await;
    assert_eq!(read_back["workspace"], "ops");
    assert_eq!(read_back["set_by_hand"].get("workspace"), None);

    let body = json!({ "title": "Release" });
    let change = api.post(&api.noor, "/v1/items/db/changes", body).await;
    assert_eq!(change.status, StatusCode::CREATED, "{}", change.body);
    assert_eq!(change.body["workspace"], "ops");
    for (path, expected) in [
        ("/v1/items?workspace=ops", 1),
        ("/v1/items?workspace=general", 1),
        ("/v1/services?workspace=ops", 0),
        ("/v1/changes?workspace=ops", 1),
        ("/v1/changes?workspace=general", 0),
    ] {
        let found = read(&api, path).await;
        assert_eq!(found["items"].as_array().unwrap().len(), expected, "{path}");
    }
    for path in [
        "/v1/items?workspace=nope",
        "/v1/services?workspace=nope",
        "/v1/changes?workspace=nope",
    ] {
        let refused = api.get(path).await;
        assert_eq!(refused.body["code"], "unknown_workspace", "{path}");
    }

    // Only a person moves it.
    let refused = api
        .send(
            &api.agent,
            "PUT",
            "/v1/items/db",
            &[],
            json!({ "workspace": "general", "kind": "database" }),
        )
        .await;
    assert_eq!(
        refused.body["code"], "agent_not_allowed",
        "{}",
        refused.body
    );
    let moved = item(
        &api,
        "db",
        json!({ "workspace": "general", "kind": "database" }),
    )
    .await;
    assert_eq!(moved["workspace"], "general");

    api.archive_workspace("org_1", "ops").await;
    for key in ["db", "new"] {
        let path = format!("/v1/items/{key}");
        let refused = api.put(&path, json!({ "workspace": "ops" })).await;
        assert_eq!(refused.body["code"], "workspace_archived", "{key}");
    }
}

#[sqlx::test(migrations = false)]
async fn a_source_only_places_what_is_new(pool: PgPool) {
    let api = catalog(pool).await;
    sync(&api, "aws", json!([{ "key": "db" }])).await;
    api.workspace("org_1", "ops").await;
    api.workspace("org_1", "web").await;

    // Nothing new, so there is nothing to say.
    sync(&api, "aws", json!([{ "key": "db", "workspace": "ops" }])).await;
    assert_eq!(read(&api, "/v1/items/db").await["workspace"], "general");

    let items = json!([{ "key": "db" }, { "key": "cache" }]);
    let path = "/v1/sources/aws/items";
    let refused = api.put(path, json!({ "items": items })).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.body);
    assert_eq!(refused.body["code"], "workspace_required");
    assert!(
        refused.body["title"]
            .as_str()
            .unwrap()
            .starts_with("cache:")
    );
    // Nothing of a refused sync is stored.
    assert_eq!(
        api.get("/v1/items/cache").await.status,
        StatusCode::NOT_FOUND
    );

    let body = json!({ "workspace": "ops", "items": [
        { "key": "db" }, { "key": "cache" }, { "key": "queue", "workspace": "web" } ] });
    ok(&api, path, body).await;
    for (key, workspace) in [("db", "general"), ("cache", "ops"), ("queue", "web")] {
        let found = read(&api, &format!("/v1/items/{key}")).await;
        assert_eq!(found["workspace"], workspace, "{key}");
    }
    let body = json!({ "workspace": "web", "services": [{ "key": "shop" }] });
    ok(&api, "/v1/sources/traffic/services", body).await;
    assert_eq!(read(&api, "/v1/services/shop").await["workspace"], "web");

    api.archive_workspace("org_1", "web").await;
    let body = json!({ "workspace": "web", "items": [{ "key": "new" }] });
    let refused = api.put(path, body).await;
    assert_eq!(
        refused.body["code"], "workspace_archived",
        "{}",
        refused.body
    );
}

#[sqlx::test(migrations = false)]
async fn moving_an_item_removes_only_the_relations_with_what_stays(pool: PgPool) {
    let api = catalog(pool).await;
    api.workspace("org_1", "ops").await;
    for key in ["web", "db", "queue", "box"] {
        item(&api, key, json!({ "workspace": "general" })).await;
    }
    relate(&api, "web", &[("needs", "db")]).await;
    relate(&api, "db", &[("runs_on", "box")]).await;
    relate(&api, "queue", &[("needs", "web")]).await;
    sync(
        &api,
        "aws",
        json!([{ "key": "queue", "relations": [{ "type": "needs", "item": "db" }] }]),
    )
    .await;
    assert_eq!(
        keys(&read(&api, "/v1/items/db/impact").await),
        ["queue", "web"]
    );

    item(&api, "db", json!({ "workspace": "ops" })).await;
    let moved = read(&api, "/v1/items/db").await;
    assert_eq!(moved["relations"], json!([]), "{moved}");
    assert_eq!(moved["incoming"], json!([]), "{moved}");
    assert_eq!(keys(&read(&api, "/v1/items/db/impact").await), [""; 0]);
    // The items and what connects the ones that stayed are still there.
    for key in ["web", "queue", "box"] {
        assert_eq!(
            read(&api, &format!("/v1/items/{key}")).await["workspace"],
            "general"
        );
    }
    let queue = read(&api, "/v1/items/queue").await;
    assert_eq!(queue["relations"].as_array().unwrap().len(), 1, "{queue}");
    assert_eq!(queue["relations"][0]["item"], "web");
    let (_, answer) = api
        .tool(&api.agent, "what_breaks_if", json!({ "item": "box" }))
        .await;
    assert!(!answer.to_string().contains("db"), "{answer}");
}
