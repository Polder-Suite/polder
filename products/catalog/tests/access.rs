//! Who sees and changes what in Catalog, with a private and an open workspace.
//!
//! Noor is an admin and Mia is a member of `secret` and `open`, Eva of neither. Eva and
//! Mia are members of `general`.

#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_catalog::PRODUCT;
use polder_core::auth::ActorKind;
use polder_testing::{Answer, Api, service_token, token};
use serde_json::{Value, json};
use sqlx::PgPool;

struct World {
    api: Api,
    mia: String,
    /// An agent for Eva.
    agent: String,
}

async fn ok(api: &Api, token: &str, method: &str, path: &str, body: Value) -> Value {
    let answer = api.send(token, method, path, &[], body).await;
    assert!(answer.status.is_success(), "{path}: {}", answer.text);
    answer.body
}

/// The services `web` in `general`, `opn` in `open` and `vault` in `secret`.
async fn world(pool: PgPool) -> World {
    let api = Api::new(&PRODUCT, pool).await;
    let mia = api.roles(&PRODUCT).await;
    let agent = token(
        &api.pool,
        "org_1",
        ActorKind::Agent,
        Some("eva"),
        PRODUCT.permissions,
    )
    .await;
    for (key, workspace) in [("web", "general"), ("opn", "open"), ("vault", "secret")] {
        let body = json!({ "workspace": workspace });
        ok(&api, &api.noor, "PUT", &format!("/v1/services/{key}"), body).await;
        let path = format!("/v1/items/{key}/changes");
        let body = json!({ "title": "Release" });
        ok(&api, &api.noor, "POST", &path, body).await;
    }
    World { api, mia, agent }
}

fn assert_code(answer: &Answer, status: StatusCode, code: &str) {
    assert_eq!(answer.status, status, "{}", answer.text);
    assert_eq!(answer.body["code"], code, "{}", answer.text);
}

#[sqlx::test(migrations = false)]
async fn an_outsider_finds_nothing_of_a_private_workspace(pool: PgPool) {
    let World { api, agent, .. } = world(pool).await;
    for who in [&api.eva, &agent] {
        for path in [
            "/v1/items",
            "/v1/services",
            "/v1/changes",
            "/v1/changes?service=vault",
            "/v1/items/web",
            "/v1/items/web/impact",
            "/v1/items/opn/impact",
            "/v1/services/web",
            "/v1/services/opn/impact",
            "/v1/workspaces",
        ] {
            let text = ok(&api, who, "GET", path, Value::Null).await.to_string();
            assert!(!text.contains("vault"), "{path}: {text}");
            assert!(!text.contains("secret"), "{path}: {text}");
        }
        // Pages of one result are full, so that nothing shows that something is left out.
        let first = ok(&api, who, "GET", "/v1/changes?limit=1", Value::Null).await;
        let cursor = first["next_cursor"].as_str().unwrap();
        let path = format!("/v1/changes?limit=1&cursor={cursor}");
        let second = ok(&api, who, "GET", &path, Value::Null).await;
        assert_eq!(second["items"].as_array().unwrap().len(), 1);
        assert_eq!(second["next_cursor"], Value::Null);

        for path in [
            "/v1/items?workspace={}",
            "/v1/services?workspace={}",
            "/v1/changes?workspace={}",
        ] {
            api.same_as_unknown(who, "GET", path, "secret", "nowhere", Value::Null)
                .await;
        }
        for path in [
            "/v1/items/{}",
            "/v1/items/{}/impact",
            "/v1/services/{}",
            "/v1/services/{}/impact",
        ] {
            api.same_as_unknown(who, "GET", path, "vault", "ghost", Value::Null)
                .await;
        }
        for path in ["/v1/items/{}/changes", "/v1/services/{}/changes"] {
            let body = json!({ "title": "x" });
            api.same_as_unknown(who, "POST", path, "vault", "ghost", body)
                .await;
        }

        for (tool, arguments) in [
            ("find_service", json!({})),
            ("find_item", json!({})),
            ("recent_changes", json!({})),
            ("what_breaks_if", json!({ "item": "opn" })),
            ("list_workspaces", json!({})),
        ] {
            let (failed, answer) = api.tool(who, tool, arguments).await;
            assert!(!failed, "{answer}");
            let text = answer.to_string();
            assert!(!text.contains("vault"), "{tool}: {text}");
            assert!(!text.contains("secret"), "{tool}: {text}");
        }
        let ask = async |name: &str| {
            let (failed, answer) = api
                .tool(who, "what_breaks_if", json!({ "item": name }))
                .await;
            assert!(failed, "{answer}");
            answer.to_string().replace(name, "x")
        };
        assert_eq!(ask("vault").await, ask("ghost").await);
    }

    // What only a person, or an administrator of items, may do.
    for (method, path, body) in [
        ("DELETE", "/v1/items/{}", Value::Null),
        ("PUT", "/v1/items/{}/relations", json!({ "relations": [] })),
        (
            "PUT",
            "/v1/services/{}/dependencies",
            json!({ "depends_on": [] }),
        ),
    ] {
        api.same_as_unknown(&api.eva, method, path, "vault", "ghost", body)
            .await;
    }
    // A hidden item as a target is one that does not exist.
    let path = "/v1/services/web/dependencies";
    let body = json!({ "depends_on": ["{}"] });
    api.same_as_unknown(&api.eva, "PUT", path, "vault", "ghost", body)
        .await;
    // A key that is taken only says that it is taken.
    let body = json!({ "workspace": "general" });
    for path in ["/v1/items/vault", "/v1/services/vault"] {
        let answer = api.send(&api.eva, "PUT", path, &[], body.clone()).await;
        assert_code(&answer, StatusCode::CONFLICT, "key_taken");
        assert!(!answer.text.contains("secret"), "{}", answer.text);
    }
    for (path, list) in [
        ("/v1/sources/scan/items", "items"),
        ("/v1/sources/scan/services", "services"),
    ] {
        let body = json!({ list: [{ "key": "vault" }] });
        let answer = api.send(&api.eva, "PUT", path, &[], body).await;
        assert_code(&answer, StatusCode::CONFLICT, "key_taken");
    }
}

#[sqlx::test(migrations = false)]
async fn nothing_connects_two_workspaces(pool: PgPool) {
    let World { api, .. } = world(pool).await;
    // Refused like an item that does not exist, also for who sees both.
    for who in [&api.noor, &api.service] {
        for other in ["opn", "vault"] {
            let path = "/v1/services/web/dependencies";
            let body = json!({ "depends_on": ["{}"] });
            api.same_as_unknown(who, "PUT", path, other, "ghost", body)
                .await;
            let path = "/v1/items/web/relations";
            let body = json!({ "relations": [{ "type": "needs", "item": "{}" }] });
            api.same_as_unknown(who, "PUT", path, other, "ghost", body)
                .await;
        }
    }
    // A sync reports such a target with the unknown ones, and keeps the rest.
    for (path, list, unknown) in [
        ("/v1/sources/scan/items", "items", "unknown_items"),
        ("/v1/sources/mesh/services", "services", "unknown_services"),
    ] {
        let relations = match list {
            "items" => json!({ "key": "web", "relations": [
                { "type": "needs", "item": "vault" }, { "type": "needs", "item": "nowhere" } ] }),
            _ => json!({ "key": "web", "depends_on": ["vault", "nowhere"] }),
        };
        let body = json!({ list: [relations] });
        let synced = ok(&api, &api.service, "PUT", path, body).await;
        assert_eq!(synced[unknown], json!(["nowhere", "vault"]), "{synced}");
    }
    let web = ok(&api, &api.noor, "GET", "/v1/items/web", Value::Null).await;
    assert_eq!(web["relations"], json!([]), "{web}");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM relations")
        .fetch_one(&api.pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test(migrations = false)]
async fn an_open_workspace_is_read_by_all_and_changed_by_its_members(pool: PgPool) {
    let World { api, mia, agent } = world(pool).await;
    for who in [&api.eva, &agent] {
        ok(&api, who, "GET", "/v1/items/opn", Value::Null).await;
        for (method, path, body) in [
            ("PUT", "/v1/services/opn", json!({ "name": "x" })),
            ("POST", "/v1/items/opn/changes", json!({ "title": "x" })),
        ] {
            let answer = api.send(who, method, path, &[], body).await;
            assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
        }
    }
    for (method, path, body) in [
        ("DELETE", "/v1/items/opn", Value::Null),
        ("PUT", "/v1/items/opn/relations", json!({ "relations": [] })),
    ] {
        let answer = api.send(&api.eva, method, path, &[], body).await;
        assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
    }
    // Nothing moves, and a workspace that is hidden is not given away by that.
    let path = "/v1/services/web";
    for who in [&api.eva, &mia, &api.noor] {
        let body = json!({ "workspace": "open" });
        let answer = api.send(who, "PUT", path, &[], body).await;
        assert_code(&answer, StatusCode::CONFLICT, "workspace_fixed");
    }
    let body = json!({ "workspace": "{}" });
    api.same_as_unknown(&api.eva, "PUT", path, "secret", "ghost", body)
        .await;
    let path = "/v1/sources/scan/services";
    let body = json!({ "services": [{ "key": "opn" }] });
    let answer = api.send(&api.eva, "PUT", path, &[], body).await;
    assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
    let body = json!({ "name": "Ours" });
    ok(&api, &mia, "PUT", "/v1/services/opn", body).await;
}

#[sqlx::test(migrations = false)]
async fn members_and_admins_see_a_private_workspace(pool: PgPool) {
    let World { api, mia, .. } = world(pool).await;
    for who in [&mia, &api.noor] {
        ok(&api, who, "GET", "/v1/items/vault", Value::Null).await;
        let changes = ok(&api, who, "GET", "/v1/changes", Value::Null).await;
        assert_eq!(changes["items"].as_array().unwrap().len(), 3);
    }
}

#[sqlx::test(migrations = false)]
async fn a_token_of_a_service_reaches_only_its_workspace(pool: PgPool) {
    let World { api, .. } = world(pool).await;
    let service = service_token(&api.pool, "org_1", "secret", PRODUCT.permissions).await;
    for path in ["/v1/items", "/v1/services", "/v1/changes"] {
        let found = ok(&api, &service, "GET", path, Value::Null).await;
        assert_eq!(
            found["items"].as_array().unwrap().len(),
            1,
            "{path}: {found}"
        );
    }
    for other in ["web", "opn"] {
        let path = "/v1/items/{}";
        api.same_as_unknown(&service, "GET", path, other, "ghost", Value::Null)
            .await;
        let body = json!({ "title": "x" });
        let path = "/v1/items/{}/changes";
        api.same_as_unknown(&service, "POST", path, other, "ghost", body)
            .await;
    }
    // A sync never depends on membership, and needs no workspace. A key that another
    // workspace has is taken.
    let path = "/v1/sources/scan/services";
    let body = json!({ "services": [{ "key": "vault", "name": "Vault" }, { "key": "safe" }] });
    let synced = ok(&api, &service, "PUT", path, body).await;
    assert_eq!(synced["synced"], 2, "{synced}");
    let made = ok(&api, &api.noor, "GET", "/v1/items/safe", Value::Null).await;
    assert_eq!(made["workspace"], "secret", "{made}");
    let body = json!({ "services": [{ "key": "web" }] });
    let answer = api.send(&service, "PUT", path, &[], body).await;
    assert_code(&answer, StatusCode::CONFLICT, "key_taken");
}
