//! Who sees and changes what in Docs, with a private and an open workspace.
//!
//! Noor is an admin, Mia is a member of `secret` and `open`, Eva of neither.

#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_core::auth::ActorKind;
use polder_docs::PRODUCT;
use polder_testing::{Answer, Api, service_token, token};
use serde_json::{Value, json};
use sqlx::PgPool;

struct World {
    api: Api,
    mia: String,
    /// An agent for Eva.
    agent: String,
    general: String,
    open: String,
    secret: String,
    /// A suggestion for the secret page.
    suggestion: String,
}

async fn ok(api: &Api, token: &str, method: &str, path: &str, body: Value) -> Value {
    let any = [("if-match", "*")];
    let answer = api.send(token, method, path, &any, body).await;
    assert!(answer.status.is_success(), "{path}: {}", answer.text);
    answer.body
}

async fn page(api: &Api, body: Value) -> String {
    let made = ok(api, &api.noor, "POST", "/v1/pages", body).await;
    made["id"].as_str().unwrap().to_owned()
}

fn edit(find: &str, replace: &str) -> Value {
    json!({ "edits": [{ "find": find, "replace": replace }] })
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
    let of = async |workspace: &str, title: &str| {
        let body = json!({ "workspace": workspace, "title": title, "body": "zebra",
            "kind": "runbook", "services": ["search"] });
        page(&api, body).await
    };
    let general = of("general", "Ours").await;
    let open = of("open", "Theirs").await;
    let secret = of("secret", "Hush").await;
    let path = format!("/v1/pages/{secret}/suggestions");
    let made = ok(&api, &api.noor, "POST", &path, edit("zebra", "okapi")).await;
    let suggestion = made["id"].as_str().unwrap().to_owned();
    World {
        api,
        mia,
        agent,
        general,
        open,
        secret,
        suggestion,
    }
}

fn assert_code(answer: &Answer, status: StatusCode, code: &str) {
    assert_eq!(answer.status, status, "{}", answer.text);
    assert_eq!(answer.body["code"], code, "{}", answer.text);
}

/// A tool answers the same for something hidden as for something unknown.
async fn same_tool(api: &Api, who: &str, tool: &str, arguments: Value, names: (&str, &str)) {
    let ask = async |name: &str| {
        let arguments = arguments.to_string().replace("{}", name);
        let arguments = serde_json::from_str(&arguments).unwrap();
        let (failed, answer) = api.tool(who, tool, arguments).await;
        assert!(failed, "{tool}: {answer}");
        answer.to_string()
    };
    let (hidden, unknown) = names;
    assert_eq!(
        ask(hidden).await.replace(hidden, unknown),
        ask(unknown).await,
        "{tool}"
    );
}

#[sqlx::test(migrations = false)]
async fn an_outsider_finds_nothing_of_a_private_workspace(pool: PgPool) {
    let World {
        api,
        agent,
        general,
        secret,
        suggestion,
        ..
    } = world(pool).await;
    for who in [&api.eva, &agent] {
        for path in [
            "/v1/pages",
            "/v1/tree",
            "/v1/search?q=zebra",
            "/v1/runbooks?service=search",
            "/v1/suggestions",
            "/v1/workspaces",
        ] {
            let found = ok(&api, who, "GET", path, Value::Null).await;
            let text = found.to_string();
            assert!(!text.contains(&secret), "{path}: {text}");
            assert!(!text.contains("secret") && !text.contains("Hush"), "{text}");
        }
        // Pages of one result are full, so that nothing shows that something is left out.
        let first = ok(&api, who, "GET", "/v1/search?q=zebra&limit=1", Value::Null).await;
        assert_eq!(first["items"].as_array().unwrap().len(), 1);
        let cursor = first["next_cursor"].as_str().unwrap();
        let path = format!("/v1/search?q=zebra&limit=1&cursor={cursor}");
        let second = ok(&api, who, "GET", &path, Value::Null).await;
        assert_eq!(second["items"].as_array().unwrap().len(), 1);
        assert_eq!(second["next_cursor"], Value::Null);

        for path in [
            "/v1/pages?workspace={}",
            "/v1/tree?workspace={}",
            "/v1/search?q=zebra&workspace={}",
            "/v1/suggestions?workspace={}",
            "/v1/runbooks?service=search&workspace={}",
            "/v1/workspaces/{}/settings",
        ] {
            api.same_as_unknown(who, "GET", path, "secret", "nothere", Value::Null)
                .await;
        }
        for path in [
            "/v1/pages/{}",
            "/v1/pages/{}/revisions",
            "/v1/pages/{}/revisions/1",
            "/v1/pages/{}/suggestions",
        ] {
            api.same_as_unknown(who, "GET", path, &secret, "pag_nothere", Value::Null)
                .await;
        }
        api.same_as_unknown(
            who,
            "GET",
            "/v1/suggestions/{}",
            &suggestion,
            "sug_nothere",
            Value::Null,
        )
        .await;

        for (path, body) in [
            ("/v1/pages/{}/suggestions", edit("zebra", "okapi")),
            ("/v1/pages/{}/revisions/1/restore", Value::Null),
        ] {
            api.same_as_unknown(who, "POST", path, &secret, "pag_nothere", body)
                .await;
        }
        let title = json!({ "title": "x" });
        api.same_as_unknown(who, "PATCH", "/v1/pages/{}", &secret, "pag_nothere", title)
            .await;
        // Under a hidden page, new or moved.
        let new = json!({ "title": "x", "parent": "{}" });
        api.same_as_unknown(who, "POST", "/v1/pages", &secret, "pag_nothere", new)
            .await;
        let new = json!({ "title": "x", "workspace": "{}" });
        api.same_as_unknown(who, "POST", "/v1/pages", "secret", "nothere", new)
            .await;

        for (tool, arguments) in [
            ("search_docs", json!({ "q": "zebra" })),
            ("find_runbook", json!({ "service": "search" })),
            ("list_workspaces", json!({})),
        ] {
            let (failed, answer) = api.tool(who, tool, arguments).await;
            assert!(!failed, "{answer}");
            let text = answer.to_string();
            assert!(!text.contains(&secret), "{tool}: {text}");
            assert!(!text.contains("secret") && !text.contains("Hush"), "{text}");
        }
        let names = (secret.as_str(), "pag_nothere");
        same_tool(&api, who, "read_page", json!({ "page": "{}" }), names).await;
        let new = json!({ "title": "x", "parent": "{}" });
        same_tool(&api, who, "write_page", new, names).await;
        let mut arguments = edit("zebra", "okapi");
        arguments["page"] = json!("{}");
        same_tool(&api, who, "suggest_edit", arguments, names).await;
    }
    // What only a person may do.
    for (path, body) in [
        ("/v1/pages/{}/archive", Value::Null),
        ("/v1/pages/{}/unarchive", Value::Null),
    ] {
        api.same_as_unknown(&api.eva, "POST", path, &secret, "pag_nothere", body)
            .await;
    }
    for (action, body) in [("accept", Value::Null), ("reject", json!({}))] {
        let path = format!("/v1/suggestions/{{}}/{action}");
        api.same_as_unknown(&api.eva, "POST", &path, &suggestion, "sug_nothere", body)
            .await;
    }
    let settings = json!({ "agents_edit_directly": true });
    let path = "/v1/workspaces/{}/settings";
    api.same_as_unknown(&api.eva, "PUT", path, "secret", "nothere", settings)
        .await;
    let path = format!("/v1/pages/{general}");
    api.same_as_unknown(
        &api.eva,
        "PATCH",
        &path,
        &secret,
        "pag_nothere",
        json!({ "parent": "{}" }),
    )
    .await;
}

#[sqlx::test(migrations = false)]
async fn an_open_workspace_is_read_by_all_and_changed_by_its_members(pool: PgPool) {
    let World {
        api,
        mia,
        agent,
        general,
        open,
        ..
    } = world(pool).await;
    let path = format!("/v1/pages/{open}/suggestions");
    let made = ok(&api, &mia, "POST", &path, edit("zebra", "okapi")).await;
    let suggestion = made["id"].as_str().unwrap();
    let any = [("if-match", "*")];
    let new = json!({ "title": "x", "parent": open });
    for who in [&api.eva, &agent] {
        let read = format!("/v1/pages/{open}");
        ok(&api, who, "GET", &read, Value::Null).await;
        ok(
            &api,
            who,
            "GET",
            &format!("{read}/revisions/1"),
            Value::Null,
        )
        .await;
        for (path, body) in [
            (format!("{read}/suggestions"), edit("zebra", "okapi")),
            ("/v1/pages".to_owned(), new.clone()),
        ] {
            let answer = api.send(who, "POST", &path, &any, body).await;
            assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
        }
    }
    let settings = "/v1/workspaces/open/settings";
    for (method, path, body) in [
        (
            "PATCH",
            format!("/v1/pages/{open}"),
            json!({ "title": "x" }),
        ),
        ("POST", format!("/v1/pages/{open}/archive"), Value::Null),
        (
            "POST",
            format!("/v1/pages/{open}/revisions/1/restore"),
            Value::Null,
        ),
        (
            "POST",
            format!("/v1/suggestions/{suggestion}/accept"),
            Value::Null,
        ),
        (
            "POST",
            format!("/v1/suggestions/{suggestion}/reject"),
            json!({}),
        ),
        (
            "PUT",
            settings.to_owned(),
            json!({ "agents_edit_directly": true }),
        ),
    ] {
        let answer = api.send(&api.eva, method, &path, &any, body).await;
        assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
    }
    // Nothing moves, and what is hidden is not given away by that.
    let path = format!("/v1/pages/{general}");
    let collections = ok(&api, &api.noor, "GET", "/v1/collections", Value::Null).await;
    let of = |workspace: &str| {
        let items = collections["items"].as_array().unwrap();
        let found = items.iter().find(|one| one["workspace"] == workspace);
        found.unwrap()["id"].as_str().unwrap().to_owned()
    };
    for who in [&api.eva, &mia, &api.noor] {
        for body in [
            json!({ "workspace": "open" }),
            json!({ "collection": of("open") }),
        ] {
            let answer = api.send(who, "PATCH", &path, &any, body).await;
            assert_code(&answer, StatusCode::CONFLICT, "workspace_fixed");
        }
    }
    for (field, hidden, unknown) in [
        ("workspace", "secret".to_owned(), "ghost"),
        ("collection", of("secret"), "col_nothere"),
    ] {
        let mut answers = Vec::new();
        for value in [hidden.as_str(), unknown] {
            let body = json!({ field: value });
            let answer = api.send(&api.eva, "PATCH", &path, &any, body).await;
            assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{}", answer.text);
            answers.push(answer.text.replace(value, "{}"));
        }
        assert_eq!(answers[0], answers[1]);
    }
    let path = format!("/v1/suggestions/{suggestion}/accept");
    ok(&api, &mia, "POST", &path, Value::Null).await;
}

#[sqlx::test(migrations = false)]
async fn members_admins_and_services_see_a_private_workspace(pool: PgPool) {
    let World {
        api,
        mia,
        secret,
        suggestion,
        ..
    } = world(pool).await;
    for who in [&mia, &api.noor] {
        let read = format!("/v1/pages/{secret}");
        ok(&api, who, "GET", &read, Value::Null).await;
        let path = format!("/v1/suggestions/{suggestion}");
        ok(&api, who, "GET", &path, Value::Null).await;
        let found = ok(&api, who, "GET", "/v1/search?q=zebra", Value::Null).await;
        assert_eq!(found["items"].as_array().unwrap().len(), 3);
    }
    let path = format!("/v1/suggestions/{suggestion}/accept");
    ok(&api, &mia, "POST", &path, Value::Null).await;
}

#[sqlx::test(migrations = false)]
async fn what_was_written_in_private_stays_hidden_of_a_page_that_moved_before(pool: PgPool) {
    let World { api, secret, .. } = world(pool).await;
    let child = page(&api, json!({ "parent": secret, "title": "Password" })).await;
    let path = format!("/v1/pages/{child}/suggestions");
    let body = json!({ "edits": [{ "find": "", "replace": "swordfish" }] });
    let made = ok(&api, &api.noor, "POST", &path, body).await;
    let suggestion = made["id"].as_str().unwrap().to_owned();
    let path = format!("/v1/pages/{child}");
    // Pages could move between workspaces once. Nothing does that anymore, so here it is
    // done in the database.
    for statement in [
        "UPDATE pages SET parent = NULL, title = 'Public', revision = 2,
            (workspace_id, collection_id) = (SELECT c.workspace_id, c.id FROM collections c
                JOIN workspaces w ON w.id = c.workspace_id WHERE w.key = 'general' LIMIT 1)
         WHERE id = $1",
        "INSERT INTO revisions (organisation_id, page, revision, action, changed, title, body,
            position, kind, services, actor, at, written_in)
         SELECT organisation_id, id, 2, 'changed', '{workspace,title}', title, body, position,
            kind, services, 'person', now(), workspace_id FROM pages WHERE id = $1",
    ] {
        sqlx::query(statement)
            .bind(&child)
            .execute(&api.pool)
            .await
            .unwrap();
    }

    let history = format!("{path}/revisions");
    let seen = ok(&api, &api.eva, "GET", &history, Value::Null).await;
    assert_eq!(seen["items"].as_array().unwrap().len(), 1, "{seen}");
    assert_eq!(seen["items"][0]["revision"], 2);
    assert_eq!(seen["items"][0]["parent"], Value::Null);
    assert!(!seen.to_string().contains("Password"));
    let all = ok(&api, &api.noor, "GET", &history, Value::Null).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 2);

    let old = format!("{history}/1");
    let refused = api.send(&api.eva, "GET", &old, &[], Value::Null).await;
    assert_code(&refused, StatusCode::NOT_FOUND, "not_found");
    let title = refused.body["title"].as_str().unwrap();
    assert_eq!(title, format!("The page {child} has no revision 1"));
    api.same_as_unknown(
        &api.eva,
        "GET",
        "/v1/suggestions/{}",
        &suggestion,
        "sug_nothere",
        Value::Null,
    )
    .await;
    let list = ok(&api, &api.eva, "GET", "/v1/suggestions", Value::Null).await;
    assert_eq!(list["items"], json!([]));
}

#[sqlx::test(migrations = false)]
async fn a_token_of_a_service_reaches_only_its_workspace(pool: PgPool) {
    let World {
        api,
        general,
        secret,
        ..
    } = world(pool).await;
    let service = service_token(&api.pool, "org_1", "secret", PRODUCT.permissions).await;
    let found = ok(&api, &service, "GET", "/v1/search?q=zebra", Value::Null).await;
    assert_eq!(found["items"].as_array().unwrap().len(), 1, "{found}");
    let path = "/v1/pages/{}";
    api.same_as_unknown(&service, "GET", path, &general, "pag_nothere", Value::Null)
        .await;
    ok(
        &api,
        &service,
        "GET",
        &format!("/v1/pages/{secret}"),
        Value::Null,
    )
    .await;
    // Something new needs no workspace: it is that of the token.
    let made = ok(
        &api,
        &service,
        "POST",
        "/v1/pages",
        json!({ "title": "New" }),
    )
    .await;
    assert_eq!(made["workspace"], "secret", "{made}");
}

#[sqlx::test(migrations = false)]
async fn collections_are_seen_and_changed_with_their_workspace(pool: PgPool) {
    let World {
        api, mia, agent, ..
    } = world(pool).await;
    let found = ok(&api, &api.noor, "GET", "/v1/collections", Value::Null).await;
    let of = |workspace: &str| {
        let items = found["items"].as_array().unwrap();
        let one = items.iter().find(|one| one["workspace"] == workspace);
        one.unwrap()["id"].as_str().unwrap().to_owned()
    };
    let (secret, open) = (of("secret"), of("open"));

    for who in [&api.eva, &agent] {
        let seen = ok(&api, who, "GET", "/v1/collections", Value::Null).await;
        assert!(!seen.to_string().contains(&secret), "{seen}");
        let (failed, seen) = api.tool(who, "list_collections", json!({})).await;
        assert!(!failed && !seen.to_string().contains(&secret), "{seen}");
        for path in ["/v1/pages?collection={}", "/v1/tree?collection={}"] {
            api.same_as_unknown(who, "GET", path, &secret, "col_nothere", Value::Null)
                .await;
        }
        let new = json!({ "title": "x", "collection": "{}" });
        api.same_as_unknown(who, "POST", "/v1/pages", &secret, "col_nothere", new)
            .await;
        let names = (secret.as_str(), "col_nothere");
        let new = json!({ "title": "x", "collection": "{}" });
        same_tool(&api, who, "write_page", new, names).await;
    }
    api.same_as_unknown(
        &api.eva,
        "GET",
        "/v1/collections?workspace={}",
        "secret",
        "nothere",
        Value::Null,
    )
    .await;
    for (method, body) in [("PATCH", json!({ "name": "x" })), ("DELETE", Value::Null)] {
        let path = "/v1/collections/{}";
        api.same_as_unknown(&api.eva, method, path, &secret, "col_nothere", body.clone())
            .await;
        // Seen, and not theirs to change.
        let path = format!("/v1/collections/{open}");
        let refused = api.send(&api.eva, method, &path, &[], body).await;
        assert_code(&refused, StatusCode::FORBIDDEN, "not_a_member");
    }
    let body = json!({ "workspace": "open", "name": "x" });
    let refused = api
        .send(&api.eva, "POST", "/v1/collections", &[], body.clone())
        .await;
    assert_code(&refused, StatusCode::FORBIDDEN, "not_a_member");
    ok(&api, &mia, "POST", "/v1/collections", body).await;
}
