//! Who sees and changes what in Work, with a private and an open workspace.
//!
//! Noor is an admin, Mia is a member of `secret` and `open`, Eva of neither.

#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_core::auth::ActorKind;
use polder_testing::{Answer, Api, service_token, token};
use polder_work::PRODUCT;
use serde_json::{Value, json};
use sqlx::PgPool;

struct World {
    api: Api,
    mia: String,
    /// An agent for Eva.
    agent: String,
    /// The id of a cycle of SEC.
    cycle: String,
}

async fn ok(api: &Api, token: &str, method: &str, path: &str, body: Value) -> Value {
    let answer = api.send(token, method, path, &[], body).await;
    assert!(answer.status.is_success(), "{path}: {}", answer.text);
    answer.body
}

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
    for (key, workspace) in [("PAY", "general"), ("OPN", "open"), ("SEC", "secret")] {
        let body = json!({ "name": key, "workspace": workspace });
        ok(&api, &api.noor, "PUT", &format!("/v1/projects/{key}"), body).await;
    }
    for project in ["PAY", "OPN", "SEC"] {
        let body = json!({ "project": project, "title": "Zebra", "services": ["search"],
            "assignee": "eva" });
        ok(&api, &api.noor, "POST", "/v1/items", body).await;
    }
    let body = json!({ "text": "Only for us" });
    ok(&api, &api.noor, "POST", "/v1/items/SEC-1/comments", body).await;
    let body = json!({ "name": "Sprint", "starts_on": "2027-01-04", "ends_on": "2027-01-15" });
    let cycle = ok(&api, &api.noor, "POST", "/v1/projects/SEC/cycles", body).await;
    let cycle = cycle["id"].as_str().unwrap().to_owned();
    World {
        api,
        mia,
        agent,
        cycle,
    }
}

fn keys(list: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["key"].as_str().unwrap())
        .collect();
    keys.sort_unstable();
    keys
}

fn assert_code(answer: &Answer, status: StatusCode, code: &str) {
    assert_eq!(answer.status, status, "{}", answer.text);
    assert_eq!(answer.body["code"], code, "{}", answer.text);
}

/// Every item, one page of one at a time.
async fn walk(api: &Api, token: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut path = "/v1/items?limit=1".to_owned();
    loop {
        let page = ok(api, token, "GET", &path, Value::Null).await;
        let items = page["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "no page comes up short: {page}");
        found.push(items[0]["key"].as_str().unwrap().to_owned());
        let Some(cursor) = page["next_cursor"].as_str() else {
            return found;
        };
        path = format!("/v1/items?limit=1&cursor={cursor}");
    }
}

#[sqlx::test(migrations = false)]
async fn an_outsider_finds_nothing_of_a_private_workspace(pool: PgPool) {
    let World {
        api, agent, cycle, ..
    } = world(pool).await;
    for who in [&api.eva, &agent] {
        let projects = ok(&api, who, "GET", "/v1/projects", Value::Null).await;
        assert_eq!(keys(&projects), ["OPN", "PAY"]);
        let items = ok(&api, who, "GET", "/v1/items", Value::Null).await;
        assert_eq!(keys(&items), ["OPN-1", "PAY-1"]);
        assert_eq!(walk(&api, who).await, ["OPN-1", "PAY-1"]);
        let workspaces = ok(&api, who, "GET", "/v1/workspaces", Value::Null).await;
        assert_eq!(keys(&workspaces), ["general", "open"]);

        for path in [
            "/v1/items?workspace={}",
            "/v1/projects?workspace={}",
            "/v1/projects/PAY/board?workspace={}",
        ] {
            api.same_as_unknown(who, "GET", path, "secret", "nothere", Value::Null)
                .await;
        }
        for path in [
            "/v1/projects/{}",
            "/v1/projects/{}/board",
            "/v1/projects/{}/cycles",
            "/v1/items/{}-1",
            "/v1/items/{}-1/comments",
            "/v1/items/{}-1/history",
        ] {
            api.same_as_unknown(who, "GET", path, "SEC", "ZZZ", Value::Null)
                .await;
        }
        let path = format!("/v1/projects/{{}}/cycles/{cycle}");
        api.same_as_unknown(who, "GET", &path, "SEC", "ZZZ", Value::Null)
            .await;
        let path = format!("/v1/projects/PAY/cycles/{cycle}");
        let answer = api.send(who, "GET", &path, &[], Value::Null).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.text);

        let dates = json!({ "name": "x", "starts_on": "2027-01-04", "ends_on": "2027-01-15" });
        let complete = json!({ "unfinished_to": "backlog" });
        for (method, path, body) in [
            (
                "PATCH",
                "/v1/items/{}-1".to_owned(),
                json!({ "title": "x" }),
            ),
            ("DELETE", "/v1/items/{}-1".to_owned(), Value::Null),
            (
                "POST",
                "/v1/items/{}-1/move".to_owned(),
                json!({ "position": "last" }),
            ),
            (
                "POST",
                "/v1/items/{}-1/comments".to_owned(),
                json!({ "text": "x" }),
            ),
            (
                "POST",
                "/v1/items".to_owned(),
                json!({ "project": "{}", "title": "x" }),
            ),
            (
                "POST",
                "/v1/items/batch".to_owned(),
                json!({ "operations": [{ "create": { "project": "{}", "title": "x" } }] }),
            ),
            (
                "POST",
                "/v1/items/batch".to_owned(),
                json!({ "operations": [{ "update": { "key": "{}-1", "title": "x" } }] }),
            ),
            ("POST", "/v1/projects/{}/cycles".to_owned(), dates),
            (
                "PATCH",
                format!("/v1/projects/{{}}/cycles/{cycle}"),
                json!({ "name": "x" }),
            ),
            (
                "POST",
                format!("/v1/projects/{{}}/cycles/{cycle}/start"),
                json!({}),
            ),
            (
                "POST",
                format!("/v1/projects/{{}}/cycles/{cycle}/complete"),
                complete,
            ),
        ] {
            api.same_as_unknown(who, method, &path, "SEC", "ZZZ", body)
                .await;
        }
        // A cycle that is hidden is not one to put something in.
        let body = json!({ "project": "PAY", "title": "x", "cycle": "{}" });
        api.same_as_unknown(who, "POST", "/v1/items", &cycle, "cyc_nothere", body)
            .await;

        for (tool, arguments) in [
            ("find_work", json!({})),
            ("what_is_next", json!({})),
            ("list_workspaces", json!({})),
        ] {
            let (failed, answer) = api.tool(who, tool, arguments).await;
            assert!(!failed, "{answer}");
            let text = answer.to_string();
            assert!(!text.contains("SEC") && !text.contains("secret"), "{text}");
        }
        for (tool, arguments) in [
            ("get_work", json!({ "key": "{}-1" })),
            ("create_work", json!({ "project": "{}", "title": "x" })),
            ("update_work", json!({ "key": "{}-1", "comment": "x" })),
            ("find_work", json!({ "workspace": "{}" })),
        ] {
            let ask = async |name: &str| {
                let arguments = arguments.to_string().replace("{}", name);
                let arguments = serde_json::from_str(&arguments).unwrap();
                let (failed, answer) = api.tool(who, tool, arguments).await;
                assert!(failed, "{answer}");
                answer.to_string()
            };
            let (hidden, unknown) = match tool {
                "find_work" => ("secret", "nothere"),
                _ => ("SEC", "ZZZ"),
            };
            assert_eq!(
                ask(hidden).await.replace(hidden, unknown),
                ask(unknown).await,
                "{tool}"
            );
        }
    }
    // A key that is taken only says that it is taken.
    let body = json!({ "name": "x", "workspace": "general" });
    let answer = api
        .send(&api.eva, "PUT", "/v1/projects/SEC", &[], body)
        .await;
    assert_code(&answer, StatusCode::CONFLICT, "key_taken");
    assert!(!answer.text.contains("secret"), "{}", answer.text);
}

#[sqlx::test(migrations = false)]
async fn an_open_workspace_is_read_by_all_and_changed_by_its_members(pool: PgPool) {
    let World {
        api, mia, agent, ..
    } = world(pool).await;
    for who in [&api.eva, &agent] {
        ok(&api, who, "GET", "/v1/items/OPN-1", Value::Null).await;
        ok(&api, who, "GET", "/v1/projects/OPN/board", Value::Null).await;
        for (method, path, body) in [
            ("PATCH", "/v1/items/OPN-1", json!({ "title": "x" })),
            (
                "POST",
                "/v1/items/OPN-1/move",
                json!({ "position": "last" }),
            ),
            ("POST", "/v1/items/OPN-1/comments", json!({ "text": "x" })),
            (
                "POST",
                "/v1/items",
                json!({ "project": "OPN", "title": "x" }),
            ),
        ] {
            let answer = api.send(who, method, path, &[], body).await;
            assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
        }
    }
    let answer = api
        .send(&api.eva, "DELETE", "/v1/items/OPN-1", &[], Value::Null)
        .await;
    assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
    let dates = json!({ "name": "x", "starts_on": "2027-01-04", "ends_on": "2027-01-15" });
    let path = "/v1/projects/OPN/cycles";
    let answer = api.send(&api.eva, "POST", path, &[], dates).await;
    assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
    // Nothing moves, and a workspace that is hidden is not given away by that.
    let path = "/v1/projects/PAY";
    for who in [&api.eva, &mia, &api.noor] {
        let body = json!({ "name": "PAY", "workspace": "open" });
        let answer = api.send(who, "PUT", path, &[], body).await;
        assert_code(&answer, StatusCode::CONFLICT, "workspace_fixed");
    }
    let body = json!({ "name": "PAY", "workspace": "{}" });
    api.same_as_unknown(&api.eva, "PUT", path, "secret", "ghost", body)
        .await;

    let body = json!({ "title": "Ours" });
    ok(&api, &mia, "PATCH", "/v1/items/OPN-1", body).await;
}

#[sqlx::test(migrations = false)]
async fn members_admins_and_services_see_a_private_workspace(pool: PgPool) {
    let World { api, mia, .. } = world(pool).await;
    for who in [&mia, &api.noor] {
        let items = ok(&api, who, "GET", "/v1/items", Value::Null).await;
        assert_eq!(keys(&items), ["OPN-1", "PAY-1", "SEC-1"]);
        ok(&api, who, "GET", "/v1/items/SEC-1/history", Value::Null).await;
    }
    for who in [&mia, &api.noor] {
        let body = json!({ "title": "Still ours" });
        ok(&api, who, "PATCH", "/v1/items/SEC-1", body).await;
    }
}

#[sqlx::test(migrations = false)]
async fn an_answer_is_not_given_again_to_someone_who_lost_sight_of_it(pool: PgPool) {
    let World { api, mia, .. } = world(pool).await;
    let body = json!({ "project": "SEC", "title": "Twice" });
    let key = [("idempotency-key", "the-same")];
    let first = api
        .send(&mia, "POST", "/v1/items", &key, body.clone())
        .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.text);
    let again = api
        .send(&mia, "POST", "/v1/items", &key, body.clone())
        .await;
    assert_eq!(again.text, first.text);

    sqlx::query("DELETE FROM workspace_members WHERE subject = 'sub_mia'")
        .execute(&api.pool)
        .await
        .unwrap();
    let refused = api.send(&mia, "POST", "/v1/items", &key, body).await;
    assert_code(&refused, StatusCode::CONFLICT, "answer_not_available");
    assert!(!refused.text.contains("SEC"), "{}", refused.text);
    let answer = api
        .send(&mia, "GET", "/v1/items/SEC-1", &[], Value::Null)
        .await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.text);
}

#[sqlx::test(migrations = false)]
async fn a_token_of_a_service_reaches_only_its_workspace(pool: PgPool) {
    let World { api, .. } = world(pool).await;
    let service = service_token(&api.pool, "org_1", "secret", PRODUCT.permissions).await;
    let items = ok(&api, &service, "GET", "/v1/items", Value::Null).await;
    assert_eq!(keys(&items), ["SEC-1"]);
    for path in ["/v1/items/{}-1", "/v1/projects/{}/board"] {
        for other in ["PAY", "OPN"] {
            api.same_as_unknown(&service, "GET", path, other, "NOPE", Value::Null)
                .await;
        }
    }
    let body = json!({ "title": "x" });
    api.same_as_unknown(&service, "PATCH", "/v1/items/{}-1", "PAY", "NOPE", body)
        .await;
}
