#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_catalog::PRODUCT;
use polder_core::auth::ActorKind;
use polder_testing::{Api, token};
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

async fn sync(api: &Api, source: &str, services: Value) -> Value {
    let path = format!("/v1/sources/{source}/services");
    ok(api, &path, json!({ "services": services })).await
}

#[sqlx::test(migrations = false)]
async fn a_service_can_be_saved_and_found(pool: PgPool) {
    let api = catalog(pool).await;
    let body = json!({ "name": "Checkout API", "owner": "orders" });
    ok(&api, "/v1/services/checkout-api", body.clone()).await;
    ok(&api, "/v1/services/checkout-api", body).await;
    ok(
        &api,
        "/v1/services/search",
        json!({ "description": "Finds products, 100%" }),
    )
    .await;

    for (query, expected) in [
        ("", vec!["checkout-api", "search"]),
        ("?owner=orders", vec!["checkout-api"]),
        ("?q=CHECKOUT", vec!["checkout-api"]),
        ("?q=100%25", vec!["search"]),
        ("?q=%25%25", vec![]),
        ("?limit=1", vec!["checkout-api"]),
        ("?limit=1&cursor=checkout-api", vec!["search"]),
    ] {
        let list = api.get(&format!("/v1/services{query}")).await.body;
        let keys: Vec<&Value> = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| &s["key"])
            .collect();
        assert_eq!(keys, expected, "{query}");
    }
    // Without a name, the key is the name.
    assert_eq!(api.get("/v1/services/search").await.body["name"], "search");
}

#[sqlx::test(migrations = false)]
async fn mistakes_are_explained(pool: PgPool) {
    let api = catalog(pool).await;
    ok(&api, "/v1/services/web", json!({})).await;
    for (path, body, status) in [
        (
            "/v1/services/Web%20Shop",
            json!({}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/v1/services/web",
            json!({ "owner": "ghosts" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/v1/services/web",
            json!({ "name": "a\u{0}b" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/v1/services/web/dependencies",
            json!({ "depends_on": ["web"] }),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/v1/services/web/dependencies",
            json!({ "depends_on": ["ghost"] }),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/v1/services/ghost/dependencies",
            json!({ "depends_on": [] }),
            StatusCode::NOT_FOUND,
        ),
        (
            "/v1/teams/new",
            json!({ "name": "New", "members": ["ghost"] }),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/v1/sources/aws/services",
            json!({ "services": [{ "key": "a" }, { "key": "b" }, { "key": "a" }] }),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let answer = api.put(path, body).await;
        assert_eq!(answer.status, status, "{path}: {}", answer.body);
        assert!(answer.body["fix"].is_string());
    }
    let answer = api.get("/v1/services/ghost/impact").await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn people_win_from_machines(pool: PgPool) {
    let api = catalog(pool).await;
    ok(&api, "/v1/services/web", json!({ "name": "Web shop" })).await;
    let seen = json!([{ "key": "web", "name": "web-prod-1", "owner": "storefront" }]);
    sync(&api, "aws", seen).await;
    let service = api.get("/v1/services/web").await.body;
    assert_eq!(service["name"], "Web shop");
    // Nobody set the owner by hand, so the source fills it in.
    assert_eq!(service["owner"], "storefront");
    ok(
        &api,
        "/v1/services/web",
        json!({ "name": "Web shop", "owner": "orders" }),
    )
    .await;
    assert_eq!(api.get("/v1/services/web").await.body["owner"], "orders");
}

#[sqlx::test(migrations = false)]
async fn a_service_shows_what_was_set_by_hand(pool: PgPool) {
    let api = catalog(pool).await;
    let seen = json!([{ "key": "web", "name": "web-prod-1", "owner": "storefront" }]);
    sync(&api, "aws", seen).await;
    let nothing = json!({ "name": null, "description": null, "owner": null });
    assert_eq!(
        api.get("/v1/services/web").await.body["set_by_hand"],
        nothing
    );

    ok(
        &api,
        "/v1/services/web",
        json!({ "description": "The shop" }),
    )
    .await;
    let service = api.get("/v1/services/web").await.body;
    assert_eq!(
        service["set_by_hand"],
        json!({ "name": null, "description": "The shop", "owner": null })
    );
    // The combined value still comes from the source.
    assert_eq!(service["name"], "web-prod-1");
    assert_eq!(service["owner"], "storefront");
}

#[sqlx::test(migrations = false)]
async fn a_sync_replaces_only_its_own_part(pool: PgPool) {
    let api = catalog(pool).await;
    ok(&api, "/v1/services/by-hand", json!({})).await;
    sync(
        &api,
        "aws",
        json!([{ "key": "web" }, { "key": "search" }, { "key": "by-hand" }]),
    )
    .await;
    sync(&api, "kubernetes", json!([{ "key": "search" }])).await;

    let result = sync(&api, "aws", json!([])).await;
    assert_eq!(result["missing"], json!(["by-hand", "search", "web"]));
    let missing = async |key: &str| {
        let service = api.get(&format!("/v1/services/{key}")).await.body;
        service["missing"].as_bool().unwrap()
    };
    assert!(missing("web").await);
    // Kubernetes still sees it, and people do not need a source.
    assert!(!missing("search").await);
    assert!(!missing("by-hand").await);

    let result = sync(&api, "aws", json!([{ "key": "web" }])).await;
    assert_eq!(result["missing"], json!([]));
    assert!(!missing("web").await);
}

#[sqlx::test(migrations = false)]
async fn a_sync_reports_what_it_cannot_use(pool: PgPool) {
    let api = catalog(pool).await;
    let services = json!([
        { "key": "web", "owner": "ghosts", "depends_on": ["search", "ghost", "web"], "region": "eu" },
        { "key": "search" },
    ]);
    let result = sync(&api, "aws", services).await;
    assert_eq!(result["synced"], 2);
    assert_eq!(result["unknown_teams"], json!(["ghosts"]));
    assert_eq!(result["unknown_services"], json!(["ghost"]));
    let impact = api.get("/v1/services/search/impact").await.body;
    assert_eq!(impact["items"][0]["key"], "web");
}

#[sqlx::test(migrations = false)]
async fn impact_shows_owners_and_how_sure_we_are(pool: PgPool) {
    let api = catalog(pool).await;
    for (key, owner) in [
        ("checkout-api", "orders"),
        ("web-shop", "storefront"),
        ("order-service", "orders"),
    ] {
        ok(
            &api,
            &format!("/v1/services/{key}"),
            json!({ "owner": owner }),
        )
        .await;
    }
    let needs = json!({ "depends_on": ["checkout-api", "checkout-api"] });
    ok(&api, "/v1/services/order-service/dependencies", needs).await;
    sync(
        &api,
        "mesh",
        json!([{ "key": "web-shop", "depends_on": ["checkout-api"] }]),
    )
    .await;

    let impact = api
        .get("/v1/services/checkout-api/impact?direction=up&depth=2")
        .await
        .body;
    assert_eq!(
        impact["items"],
        json!([
            { "key": "order-service", "workspace": "general", "depth": 1, "owner": "orders", "known_from": "declared" },
            { "key": "web-shop", "workspace": "general", "depth": 1, "owner": "storefront", "known_from": "traffic" },
        ])
    );
    // Declaring nothing leaves what the source saw.
    ok(
        &api,
        "/v1/services/web-shop/dependencies",
        json!({ "depends_on": [] }),
    )
    .await;
    let down = api
        .get("/v1/services/web-shop/impact?direction=down")
        .await
        .body;
    assert_eq!(down["items"][0]["key"], "checkout-api");
}

#[sqlx::test(migrations = false)]
async fn changes_come_newest_first(pool: PgPool) {
    let api = catalog(pool).await;
    ok(&api, "/v1/services/web", json!({})).await;
    let path = "/v1/services/web/changes";
    for (hour, title) in [(10, "first"), (12, "third"), (11, "second")] {
        let body = json!({ "title": title, "at": format!("2027-01-04T{hour}:00:00Z") });
        let answer = api.post(&api.service, path, body).await;
        assert_eq!(answer.status, StatusCode::CREATED);
    }
    let first = api
        .get("/v1/changes?since=2027-01-04T10:30:00Z&limit=1")
        .await
        .body;
    assert_eq!(first["items"][0]["title"], "third");
    let cursor = first["next_cursor"].as_str().unwrap();
    let path = format!("/v1/changes?since=2027-01-04T10:30:00Z&limit=1&cursor={cursor}");
    let second = api.get(&path).await.body;
    assert_eq!(second["items"][0]["title"], "second");
    assert_eq!(second["next_cursor"], Value::Null);
    let unknown = api
        .post(
            &api.service,
            "/v1/services/ghost/changes",
            json!({ "title": "x" }),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = false)]
async fn a_organisation_cannot_see_or_change_another(pool: PgPool) {
    let api = catalog(pool).await;
    ok(&api, "/v1/services/web", json!({ "name": "Ours" })).await;
    api.post(
        &api.service,
        "/v1/services/web/changes",
        json!({ "title": "Release" }),
    )
    .await;
    let other = token(
        &api.pool,
        "org_2",
        ActorKind::Person,
        Some("noor"),
        PRODUCT.permissions,
    )
    .await;
    for path in ["/v1/services", "/v1/changes", "/v1/teams"] {
        let list = api.send(&other, "GET", path, &[], Value::Null).await.body;
        assert_eq!(list["items"], json!([]), "{path}");
    }
    let body = json!({ "name": "Theirs" });
    api.send(&other, "PUT", "/v1/services/web", &[], body).await;
    assert_eq!(api.get("/v1/services/web").await.body["name"], "Ours");
}

#[sqlx::test(migrations = false)]
async fn an_agent_cannot_change_the_owner(pool: PgPool) {
    let api = catalog(pool).await;
    ok(
        &api,
        "/v1/services/web",
        json!({ "name": "Web", "owner": "orders" }),
    )
    .await;
    for body in [
        json!({ "owner": "storefront" }),
        json!({ "name": "No owner" }),
    ] {
        let answer = api
            .send(&api.agent, "PUT", "/v1/services/web", &[], body)
            .await;
        assert_eq!(answer.body["code"], "agent_not_allowed");
    }
    let service = api.get("/v1/services/web").await.body;
    assert_eq!(
        (&service["name"], &service["owner"]),
        (&json!("Web"), &json!("orders"))
    );
}

#[sqlx::test(migrations = false)]
async fn an_agent_can_help_through_mcp(pool: PgPool) {
    let api = catalog(pool).await;
    let new = json!({ "key": "web", "name": "Web shop", "owner": "storefront" });
    let (is_error, _) = api.tool(&api.agent, "register_service", new).await;
    assert!(!is_error);
    let change = json!({ "key": "web", "description": "What customers see" });
    let (_, service) = api.tool(&api.agent, "register_service", change).await;
    assert_eq!(service["owner"], "storefront");
    assert_eq!(service["outside_content"]["name"], "Web shop");
    let (is_error, body) = api
        .tool(
            &api.agent,
            "register_service",
            json!({ "key": "web", "owner": "orders" }),
        )
        .await;
    assert!(is_error);
    assert_eq!(body["code"], "agent_not_allowed");

    sync(
        &api,
        "mesh",
        json!([{ "key": "app", "depends_on": ["web"] }]),
    )
    .await;
    let (_, found) = api
        .tool(&api.agent, "find_service", json!({ "q": "customers" }))
        .await;
    assert_eq!(found["items"][0]["key"], "web");
    let (_, breaks) = api
        .tool(&api.agent, "what_breaks_if", json!({ "service": "web" }))
        .await;
    assert_eq!(breaks["items"][0]["key"], "app");
    api.post(
        &api.service,
        "/v1/services/web/changes",
        json!({ "title": "v2" }),
    )
    .await;
    let (_, recent) = api.tool(&api.agent, "recent_changes", json!({})).await;
    assert_eq!(recent["items"][0]["outside_content"]["title"], "v2");
}

#[track_caller]
fn assert_full(answer: &polder_testing::Answer, title: &str) {
    assert_eq!(answer.body["code"], "limit_reached", "{}", answer.body);
    assert_eq!(answer.body["title"], title);
}

#[sqlx::test(migrations = false)]
async fn what_an_organisation_can_keep_has_limits(pool: PgPool) {
    let api = catalog(pool).await;
    let own = [
        "change_records",
        "item_sources",
        "items",
        "relations",
        "teams",
    ];
    api.assert_limits(&PRODUCT, &own).await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM items")
        .fetch_one(&api.pool)
        .await
        .unwrap();
    api.limit(&PRODUCT, "items", count + 1).await;
    ok(&api, "/v1/services/limited-one", json!({ "name": "One" })).await;
    ok(
        &api,
        "/v1/services/limited-one",
        json!({ "name": "Renamed" }),
    )
    .await;
    let title = format!("The limit of {} items is reached", count + 1);
    let more = api
        .put("/v1/services/limited-two", json!({ "name": "Two" }))
        .await;
    assert_eq!(more.status, StatusCode::CONFLICT);
    assert_full(&more, &title);
    // A sync has the same limit, and then changes nothing.
    let seen = json!({ "services": [{ "key": "limited-one" }, { "key": "limited-three" }] });
    let more = api.put("/v1/sources/aws/services", seen).await;
    assert_full(&more, &title);
    sync(&api, "aws", json!([{ "key": "limited-one" }])).await;
}
