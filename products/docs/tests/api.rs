#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_core::auth::ActorKind;
use polder_docs::PRODUCT;
use polder_testing::{Answer, Api, token};
use serde_json::{Value, json};
use sqlx::PgPool;

const TEXT: &str = "Page the Platform team.\n\n## Roll back\n\nRun `deploy.sh` with the old version.\n\n```sh\n# not a heading\n./deploy.sh v212\n```\n\n## Contacts\n\nCall Noor.\n";

/// An organisation with the workspace `general`, which every organisation has.
async fn docs(pool: PgPool) -> Api {
    Api::new(&PRODUCT, pool).await
}

/// Returns the id.
async fn create(api: &Api, fields: Value) -> String {
    let mut body = json!({ "title": "Something" });
    for (name, value) in fields.as_object().unwrap() {
        body[name] = value.clone();
    }
    let answer = api.post(&api.noor, "/v1/pages", body).await;
    assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);
    answer.body["id"].as_str().unwrap().to_owned()
}

async fn page(api: &Api, id: &str) -> Value {
    let answer = api.get(&format!("/v1/pages/{id}")).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    answer.body
}

async fn patch(api: &Api, token: &str, id: &str, revision: i64, body: Value) -> Answer {
    let path = format!("/v1/pages/{id}");
    let etag = format!("\"rev-{revision}\"");
    api.send(token, "PATCH", &path, &[("if-match", &etag)], body)
        .await
}

/// Changes a page whatever its revision is, and expects that to work.
async fn change(api: &Api, id: &str, body: Value) -> Value {
    let path = format!("/v1/pages/{id}");
    let answer = api
        .send(&api.noor, "PATCH", &path, &[("if-match", "*")], body)
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    answer.body
}

async fn act(api: &Api, token: &str, path: String) -> Answer {
    api.post(token, &path, json!({})).await
}

fn edit(find: &str, replace: &str) -> Value {
    json!({ "edits": [{ "find": find, "replace": replace }] })
}

async fn suggest(api: &Api, token: &str, id: &str, body: Value) -> Answer {
    api.post(token, &format!("/v1/pages/{id}/suggestions"), body)
        .await
}

async fn suggested(api: &Api, id: &str, body: Value) -> String {
    let answer = suggest(api, &api.agent, id, body).await;
    assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);
    answer.body["id"].as_str().unwrap().to_owned()
}

fn all<'a>(list: &'a Value, field: &str) -> Vec<&'a str> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item[field].as_str().unwrap())
        .collect()
}

/// The titles in the tree, with what is under them between brackets.
fn outline(nodes: &Value) -> String {
    let nodes: Vec<String> = nodes
        .as_array()
        .unwrap()
        .iter()
        .map(|node| {
            let title = node["title"].as_str().unwrap();
            match outline(&node["children"]) {
                under if under.is_empty() => title.to_owned(),
                under => format!("{title}({under})"),
            }
        })
        .collect();
    nodes.join(" ")
}

async fn tree(api: &Api) -> String {
    outline(&api.get("/v1/tree?workspace=general").await.body["items"])
}

async fn search(api: &Api, query: &str) -> Value {
    let answer = api.get(&format!("/v1/search?{query}")).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    answer.body
}

const SETTINGS: &str = "/v1/workspaces/general/settings";

#[sqlx::test(migrations = false)]
async fn what_agents_may_do_is_set_per_workspace(pool: PgPool) {
    let api = docs(pool).await;
    let settings = api.get(SETTINGS).await.body;
    assert_eq!(
        settings,
        json!({ "workspace": "general", "agents_edit_directly": false })
    );
    let saved = api
        .put(SETTINGS, json!({ "agents_edit_directly": true }))
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(api.get(SETTINGS).await.body, saved.body);
    // Another workspace has its own.
    api.workspace("org_1", "ops").await;
    let other = api.get("/v1/workspaces/ops/settings").await.body;
    assert_eq!(other["agents_edit_directly"], false);

    let missing = api.get("/v1/workspaces/nope/settings").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    for body in [
        json!({}),
        json!({ "agents_edit_directly": true, "private": true }),
    ] {
        let refused = api.put(SETTINGS, body).await;
        assert!(refused.status.is_client_error(), "{}", refused.body);
    }
    // An agent cannot give itself more room.
    for token in [&api.agent, &api.service] {
        let body = json!({ "agents_edit_directly": true });
        let refused = api.send(token, "PUT", SETTINGS, &[], body).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
    }
}

#[sqlx::test(migrations = false)]
async fn a_page_is_made_and_read(pool: PgPool) {
    let api = docs(pool).await;
    let body = json!({ "title": " Checkout ", "body": "# One\r\ntext\r\n\r\n# One",
        "kind": "runbook", "services": ["checkout-api", "checkout-api"], "note": "First" });
    let made = api.post(&api.noor, "/v1/pages", body).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.headers["etag"], "\"rev-1\"");
    let id = made.body["id"].as_str().unwrap();
    assert!(id.starts_with("pag_"));
    let read = api.get(&format!("/v1/pages/{id}")).await;
    assert_eq!(read.headers["etag"], "\"rev-1\"");
    assert_eq!(read.body, made.body);
    assert_eq!(read.body["title"], "Checkout");
    assert_eq!(read.body["body"], "# One\ntext\n\n# One");
    assert_eq!(read.body["services"], json!(["checkout-api"]));
    assert_eq!(read.body["created_by"], "noor");
    assert_eq!(read.body["updated_actor"], "person");
    assert_eq!(read.body["link"], format!("/pages/{id}"));
    assert_eq!(
        read.body["sections"],
        json!([
            { "heading": "One", "level": 1, "anchor": "one" },
            { "heading": "One", "level": 1, "anchor": "one-1" },
        ])
    );

    for body in [
        json!({ "workspace": "nope", "title": "x" }),
        json!({ "title": " " }),
        json!({ "title": "x".repeat(201) }),
        json!({ "title": "x", "body": "x".repeat(100_001) }),
        json!({ "title": "x", "body": "a\u{0}b" }),
        json!({ "title": "x", "parent": "pag_nope" }),
        json!({ "title": "x", "position": -1 }),
        json!({ "title": "x", "kind": "wiki" }),
        json!({ "title": "x", "services": ["Not A Key"] }),
        json!({ "title": "x", "services": vec!["a"; 21] }),
        json!({ "title": "x", "note": "x".repeat(501) }),
        json!({ "title": "x", "html": "x" }),
    ] {
        let refused = api.post(&api.noor, "/v1/pages", body.clone()).await;
        let shown: String = body.to_string().chars().take(80).collect();
        assert!(refused.status.is_client_error(), "{shown}");
        assert!(refused.body["fix"].is_string());
    }
    let headers = [("idempotency-key", "one")];
    let body = json!({ "title": "Once" });
    let first = api
        .send(&api.noor, "POST", "/v1/pages", &headers, body.clone())
        .await;
    let again = api
        .send(&api.noor, "POST", "/v1/pages", &headers, body)
        .await;
    assert_eq!(first.body, again.body);

    // The largest body, with as many different words and headings as fit.
    let words: String = (0..14_000).map(|n| format!("é{n:05} ")).collect();
    create(&api, json!({ "body": words })).await;
    let headings: String = (0..10_000).map(|n| format!("# h{n:05}\n")).collect();
    create(&api, json!({ "body": headings })).await;

    let list = api.get("/v1/pages?limit=2").await.body;
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    assert!(list["items"][0].get("body").is_none());
    let cursor = list["next_cursor"].as_str().unwrap();
    let rest = api.get(&format!("/v1/pages?cursor={cursor}")).await.body;
    assert_eq!(all(&rest, "title"), ["Once", "Checkout"]);
    let runbooks = api
        .get("/v1/pages?kind=runbook&workspace=general")
        .await
        .body;
    assert_eq!(all(&runbooks, "title"), ["Checkout"]);
}

#[sqlx::test(migrations = false)]
async fn edits_apply_all_or_none(pool: PgPool) {
    let api = docs(pool).await;
    let id = create(&api, json!({ "body": TEXT })).await;
    let body = json!({
        "edits": [
            { "find": "Page the Platform team", "replace": "Page the Payments team" },
            { "find": "the Payments team.\n", "replace": "the Payments team first.\n" },
        ],
        "note": "Payments owns this since January",
        "title": "Checkout",
        "kind": "runbook",
        "services": ["checkout-api"],
    });
    let changed = patch(&api, &api.eva, &id, 1, body).await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    assert_eq!(changed.headers["etag"], "\"rev-2\"");
    let text = changed.body["body"].as_str().unwrap();
    assert!(text.starts_with("Page the Payments team first.\n\n## Roll back"));
    assert_eq!(changed.body["title"], "Checkout");
    assert_eq!(changed.body["updated_by"], "eva");
    assert_eq!(changed.body["created_by"], "noor");

    // Someone who still has revision 1.
    let stale = patch(&api, &api.noor, &id, 1, edit("Noor", "Eva")).await;
    assert_eq!(stale.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(stale.body["code"], "changed_by_someone_else");
    assert!(stale.body["title"].as_str().unwrap().contains("rev-2"));
    let path = format!("/v1/pages/{id}");
    let without = api
        .send(&api.noor, "PATCH", &path, &[], edit("Noor", "Eva"))
        .await;
    assert_eq!(without.status, StatusCode::PRECONDITION_REQUIRED);
    assert_eq!(without.body["code"], "if_match_required");

    for (second, says) in [
        (json!({ "find": "Nobody", "replace": "x" }), "exactly"),
        (json!({ "find": "deploy.sh", "replace": "x" }), "longer"),
        (json!({ "find": "", "replace": "x" }), "Only an empty page"),
    ] {
        let body = json!({ "title": "Never", "edits": [
            { "find": "Call Noor", "replace": "Call Eva" }, second ] });
        let refused = patch(&api, &api.noor, &id, 2, body).await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.body);
        assert_eq!(refused.body["code"], "edit_does_not_apply");
        let fix = refused.body["fix"].as_str().unwrap();
        assert!(fix.contains("edits[1]") && fix.contains(says), "{fix}");
        assert!(refused.body["title"].as_str().unwrap().contains("2 of 2"));
    }
    for body in [
        json!({ "title": null }),
        json!({ "kind": null }),
        json!({ "position": null }),
        json!({ "body": "x" }),
        json!({ "space": "ops" }),
        json!({ "edits": [{ "find": "Noor" }] }),
        json!({ "edits": vec![json!({ "find": "Noor", "replace": "Noor" }); 51] }),
        edit("Noor", &"x".repeat(100_000)),
    ] {
        let refused = patch(&api, &api.noor, &id, 2, body).await;
        assert!(refused.status.is_client_error(), "{}", refused.body);
    }
    assert_eq!(page(&api, &id).await, changed.body);

    // No difference is no revision.
    for body in [
        json!({}),
        json!({ "title": "Checkout" }),
        edit("Noor", "Noor"),
    ] {
        assert_eq!(change(&api, &id, body).await["revision"], 2);
    }
    // An empty page is filled with an empty find, and Windows line endings match.
    let empty = create(&api, json!({})).await;
    change(&api, &empty, edit("", "a\r\nb")).await;
    let filled = change(&api, &empty, edit("a\r\nb", "c\r\nd")).await;
    assert_eq!(filled["body"], "c\nd");

    // The search only knows the new text.
    assert_eq!(all(&search(&api, "q=payments").await, "page"), [&id]);
    assert_eq!(search(&api, "q=platform").await["items"], json!([]));

    let logged: Vec<(String, Value)> =
        sqlx::query_as("SELECT action, details FROM audit_log WHERE target = $1 ORDER BY id")
            .bind(&id)
            .fetch_all(&api.pool)
            .await
            .unwrap();
    let actions: Vec<&str> = logged.iter().map(|(action, _)| action.as_str()).collect();
    assert_eq!(actions, ["page.created", "page.changed"]);
    assert_eq!(logged[1].1["revision"], 2);
}

#[sqlx::test(migrations = false)]
async fn of_two_changes_at_once_one_wins(pool: PgPool) {
    let api = docs(pool).await;
    let id = create(&api, json!({ "body": TEXT })).await;
    let (one, two) = tokio::join!(
        patch(&api, &api.noor, &id, 1, edit("Noor", "Eva")),
        patch(&api, &api.eva, &id, 1, edit("Platform", "Payments")),
    );
    let mut statuses = [one.status.as_u16(), two.status.as_u16()];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 412]);
    assert_eq!(page(&api, &id).await["revision"], 2);
}

#[sqlx::test(migrations = false)]
async fn pages_have_a_place_in_the_tree(pool: PgPool) {
    let api = docs(pool).await;
    let a = create(&api, json!({ "title": "A" })).await;
    let b = create(&api, json!({ "title": "B" })).await;
    let c = create(&api, json!({ "title": "C", "parent": a })).await;
    create(&api, json!({ "title": "D", "parent": a, "position": 0 })).await;
    assert_eq!(tree(&api).await, "A(D C) B");

    let moved = change(&api, &b, json!({ "position": 0 })).await;
    assert_eq!(moved["position"], 0);
    assert_eq!(moved["revision"], 2);
    assert_eq!(tree(&api).await, "B A(D C)");
    // Only shifted, so not changed.
    let shifted = page(&api, &a).await;
    assert_eq!(
        (&shifted["position"], &shifted["revision"]),
        (&json!(1), &json!(1))
    );

    change(&api, &b, json!({ "parent": a, "position": 1 })).await;
    assert_eq!(tree(&api).await, "A(D B C)");
    assert_eq!(page(&api, &a).await["position"], 0);
    change(&api, &c, json!({ "parent": b, "title": "C2" })).await;
    assert_eq!(tree(&api).await, "A(D B(C2))");

    api.workspace("org_1", "ops").await;
    let elsewhere = create(&api, json!({ "workspace": "ops" })).await;
    for (parent, code) in [
        (&a, "page_under_itself"),
        (&c, "page_under_itself"),
        (&elsewhere, "invalid_request"),
        (&"pag_nope".to_owned(), "invalid_request"),
    ] {
        let refused = patch(&api, &api.noor, &a, 1, json!({ "parent": parent })).await;
        assert_eq!(refused.body["code"], code, "{}", refused.body);
    }
    change(&api, &c, json!({ "parent": null })).await;
    assert_eq!(tree(&api).await, "A(D B) C2");

    let mut parent = c;
    for _ in 1..20 {
        parent = create(&api, json!({ "parent": parent })).await;
    }
    let body = json!({ "title": "x", "parent": parent });
    let refused = api.post(&api.noor, "/v1/pages", body).await;
    assert_eq!(refused.body["code"], "tree_too_deep");
}

#[sqlx::test(migrations = false)]
async fn two_moves_at_once_make_no_circle(pool: PgPool) {
    let api = docs(pool).await;
    let a = create(&api, json!({ "title": "A" })).await;
    let b = create(&api, json!({ "title": "B" })).await;
    let (one, two) = tokio::join!(
        patch(&api, &api.noor, &a, 1, json!({ "parent": b })),
        patch(&api, &api.eva, &b, 1, json!({ "parent": a })),
    );
    let mut statuses = [one.status.as_u16(), two.status.as_u16()];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409]);
    assert_eq!(tree(&api).await.len(), "A(B)".len());
}

#[sqlx::test(migrations = false)]
async fn an_archived_page_is_hidden_and_can_come_back(pool: PgPool) {
    let api = docs(pool).await;
    let a = create(&api, json!({ "title": "A" })).await;
    let fields = json!({ "title": "B", "parent": a, "kind": "runbook",
        "services": ["search"], "body": "zebra" });
    let b = create(&api, fields).await;
    let archive = |id: &str| act(&api, &api.noor, format!("/v1/pages/{id}/archive"));
    let unarchive = |id: &str| act(&api, &api.noor, format!("/v1/pages/{id}/unarchive"));

    assert_eq!(archive(&a).await.body["code"], "page_has_children");
    let open = suggested(&api, &b, edit("zebra", "horse")).await;
    for token in [&api.agent, &api.service] {
        let refused = act(&api, token, format!("/v1/pages/{b}/archive")).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
    }
    let gone = archive(&b).await;
    assert_eq!(gone.status, StatusCode::OK, "{}", gone.body);
    assert!(gone.body["archived_at"].is_string());
    assert_eq!(gone.headers["etag"], "\"rev-2\"");
    assert_eq!(archive(&b).await.body["revision"], 2);

    assert_eq!(tree(&api).await, "A");
    assert_eq!(search(&api, "q=zebra").await["items"], json!([]));
    let runbooks = api.get("/v1/runbooks?service=search").await.body;
    assert_eq!(runbooks["items"], json!([]));
    assert_eq!(all(&api.get("/v1/pages").await.body, "title"), ["A"]);
    let archived = api.get("/v1/pages?archived=true").await.body;
    assert_eq!(all(&archived, "title"), ["B"]);
    assert_eq!(page(&api, &b).await["body"], "zebra");
    for refused in [
        patch(&api, &api.noor, &b, 2, edit("zebra", "x")).await,
        suggest(&api, &api.noor, &b, edit("zebra", "x")).await,
        act(&api, &api.noor, format!("/v1/suggestions/{open}/accept")).await,
        act(
            &api,
            &api.noor,
            format!("/v1/pages/{b}/revisions/1/restore"),
        )
        .await,
    ] {
        assert_eq!(refused.body["code"], "page_archived");
    }
    let body = json!({ "title": "x", "parent": b });
    let refused = api.post(&api.noor, "/v1/pages", body).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);

    assert_eq!(unarchive(&b).await.body["revision"], 3);
    assert_eq!(tree(&api).await, "A(B)");
    assert_eq!(all(&search(&api, "q=zebra").await, "title"), ["B"]);
    // Its parent is gone too, so it comes back at the top.
    archive(&b).await;
    archive(&a).await;
    assert_eq!(unarchive(&b).await.body["parent"], Value::Null);
    assert_eq!(tree(&api).await, "B");
}

#[sqlx::test(migrations = false)]
async fn a_page_can_have_an_emoji(pool: PgPool) {
    let api = docs(pool).await;
    let id = create(&api, json!({ "emoji": "🚀" })).await;
    assert_eq!(page(&api, &id).await["emoji"], "🚀");
    let tree = api.get("/v1/tree").await.body;
    assert_eq!(tree["items"][0]["emoji"], "🚀");

    // A change of something else keeps it.
    assert_eq!(
        change(&api, &id, json!({ "title": "Other" })).await["emoji"],
        "🚀"
    );
    assert_eq!(
        change(&api, &id, json!({ "emoji": "👩‍💻" })).await["emoji"],
        "👩‍💻"
    );
    let none = change(&api, &id, json!({ "emoji": null })).await;
    assert_eq!(none["emoji"], Value::Null);

    let path = format!("/v1/pages/{id}/revisions");
    let list = api.get(&path).await.body;
    assert_eq!(list["items"][0]["changed"], json!(["emoji"]));
    let restored = act(&api, &api.noor, format!("{path}/1/restore")).await;
    assert_eq!(restored.body["emoji"], "🚀");

    for emoji in ["", "a", "🚀🚀", &"\u{1F468}\u{200D}".repeat(20)] {
        let body = json!({ "title": "x", "emoji": emoji });
        let refused = api.post(&api.noor, "/v1/pages", body).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{emoji:?}");
        let refused = patch(&api, &api.noor, &id, 5, json!({ "emoji": emoji })).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{emoji:?}");
    }
}

#[sqlx::test(migrations = false)]
async fn every_revision_stays_and_can_be_restored(pool: PgPool) {
    let api = docs(pool).await;
    let parent = create(&api, json!({ "title": "Parent" })).await;
    let id = create(&api, json!({ "body": TEXT, "note": "First" })).await;
    let mut body = edit("Noor", "Eva");
    body["note"] = json!("Eva took over");
    body["title"] = json!("Other");
    change(&api, &id, body).await;
    change(&api, &id, json!({ "parent": parent, "kind": "runbook" })).await;

    let path = format!("/v1/pages/{id}/revisions");
    let list = api.get(&format!("{path}?limit=2")).await.body;
    let entries = list["items"].as_array().unwrap();
    assert_eq!(entries[0]["changed"], json!(["parent", "position", "kind"]));
    assert_eq!(entries[1]["changed"], json!(["title", "body"]));
    assert_eq!(entries[1]["note"], "Eva took over");
    assert_eq!(entries[1]["person"], "noor");
    assert!(entries[1].get("body").is_none());
    let cursor = list["next_cursor"].as_str().unwrap();
    let rest = api.get(&format!("{path}?cursor={cursor}")).await.body;
    assert_eq!(all(&rest, "action"), ["created"]);
    assert_eq!(rest["next_cursor"], Value::Null);
    let first = api.get(&format!("{path}/1")).await.body;
    assert_eq!(first["body"], TEXT);
    assert_eq!(first["note"], "First");

    let headers = [("if-match", "\"rev-1\"")];
    let restore = format!("{path}/1/restore");
    let stale = api
        .send(&api.noor, "POST", &restore, &headers, json!({}))
        .await;
    assert_eq!(stale.status, StatusCode::PRECONDITION_FAILED);
    let restored = act(&api, &api.eva, restore.clone()).await;
    assert_eq!(restored.headers["etag"], "\"rev-4\"");
    assert_eq!(restored.body["body"], TEXT);
    assert_eq!(restored.body["title"], "Something");
    assert_eq!(restored.body["kind"], "page");
    // The place is not part of it.
    assert_eq!(restored.body["parent"], json!(parent));
    let list = api.get(&path).await.body;
    assert_eq!(
        all(&list, "action"),
        ["restored", "changed", "changed", "created"]
    );
    assert_eq!(list["items"][0]["restored_from"], 1);
    assert_eq!(all(&search(&api, "q=noor").await, "page"), [&id]);

    for number in ["0", "9", "x", "99999999999"] {
        let missing = api.get(&format!("{path}/{number}")).await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND, "{number}");
    }
    let refused = act(&api, &api.agent, restore).await;
    assert_eq!(refused.body["code"], "agent_must_suggest");
    // Postgres itself refuses to rewrite history.
    for sql in ["UPDATE revisions SET note = 'x'", "DELETE FROM revisions"] {
        assert!(sqlx::query(sql).execute(&api.pool).await.is_err(), "{sql}");
    }
}

#[sqlx::test(migrations = false)]
async fn a_suggestion_is_accepted_on_the_current_text(pool: PgPool) {
    let api = docs(pool).await;
    let id = create(&api, json!({ "body": TEXT })).await;
    let mut body = edit("Platform", "Payments");
    body["note"] = json!("Payments owns this");
    let made = suggest(&api, &api.agent, &id, body).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["state"], "open");
    assert_eq!(made.body["applies"], true);
    assert_eq!(made.body["revision"], 1);
    assert_eq!(made.body["actor"], "agent");
    assert_eq!(made.body["person"], "noor");
    let one = made.body["id"].as_str().unwrap();
    assert_eq!(page(&api, &id).await["body"], TEXT);

    // An edit somewhere else is no problem.
    change(&api, &id, edit("Call Noor", "Call Eva")).await;
    for token in [&api.agent, &api.service] {
        for action in ["accept", "reject"] {
            let refused = act(&api, token, format!("/v1/suggestions/{one}/{action}")).await;
            assert_eq!(refused.status, StatusCode::FORBIDDEN);
        }
    }
    let accepted = act(&api, &api.eva, format!("/v1/suggestions/{one}/accept")).await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.body);
    assert_eq!(accepted.headers["etag"], "\"rev-3\"");
    let text = accepted.body["page"]["body"].as_str().unwrap();
    assert!(text.contains("Payments") && text.contains("Call Eva"));
    assert_eq!(accepted.body["suggestion"]["state"], "accepted");
    assert_eq!(accepted.body["suggestion"]["decided_by"], "eva");
    assert_eq!(accepted.body["suggestion"]["accepted_revision"], 3);
    let last = api.get(&format!("/v1/pages/{id}/revisions/3")).await.body;
    assert_eq!(last["action"], "suggestion_accepted");
    assert_eq!(last["suggestion"], one);
    assert_eq!(last["person"], "eva");
    assert_eq!(last["note"], "Payments owns this");
    for action in ["accept", "reject"] {
        let again = act(&api, &api.eva, format!("/v1/suggestions/{one}/{action}")).await;
        assert_eq!(again.body["code"], "suggestion_already_decided");
    }

    // Its text is gone, so it is refused and stays open.
    let two = suggested(&api, &id, edit("Call Eva", "Call Kim")).await;
    change(&api, &id, edit("Call Eva", "Call nobody")).await;
    let refused = act(&api, &api.eva, format!("/v1/suggestions/{two}/accept")).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.body["code"], "suggestion_does_not_apply");
    let read = api.get(&format!("/v1/suggestions/{two}")).await.body;
    assert_eq!(
        (&read["state"], &read["applies"]),
        (&json!("open"), &json!(false))
    );
    assert_eq!(page(&api, &id).await["revision"], 4);
    let path = format!("/v1/suggestions/{two}/reject");
    let rejected = api
        .post(&api.noor, &path, json!({ "note": "Too late" }))
        .await;
    assert_eq!(rejected.body["state"], "rejected");
    assert_eq!(rejected.body["decision_note"], "Too late");
    assert_eq!(page(&api, &id).await["revision"], 4);

    // Written for an older revision.
    let mut body = edit("Call Noor", "Call Kim");
    body["revision"] = json!(1);
    let old = suggest(&api, &api.noor, &id, body.clone()).await;
    assert_eq!(old.status, StatusCode::CREATED);
    assert_eq!(old.body["applies"], false);
    body["revision"] = json!(99);
    let missing = suggest(&api, &api.noor, &id, body).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    for (body, code) in [
        (edit("Nothing like it", "x"), "edit_does_not_apply"),
        (edit("nobody", "nobody"), "invalid_request"),
        (json!({ "edits": [] }), "invalid_request"),
        (json!({}), "invalid_body"),
    ] {
        let refused = suggest(&api, &api.agent, &id, body).await;
        assert_eq!(refused.body["code"], code, "{}", refused.body);
    }

    let path = format!("/v1/pages/{id}/suggestions");
    let list = api.get(&format!("{path}?limit=2")).await.body;
    assert_eq!(all(&list, "state"), ["open", "rejected"]);
    let cursor = list["next_cursor"].as_str().unwrap();
    let rest = api.get(&format!("{path}?cursor={cursor}")).await.body;
    assert_eq!(all(&rest, "id"), [one]);
    let open = api
        .get("/v1/suggestions?state=open&workspace=general")
        .await
        .body;
    assert_eq!(all(&open, "page_title"), ["Something"]);
    api.workspace("org_1", "ops").await;
    let none = api.get("/v1/suggestions?workspace=ops").await.body;
    assert_eq!(none["items"], json!([]));
}

#[sqlx::test(migrations = false)]
async fn two_people_accepting_at_once_apply_it_once(pool: PgPool) {
    let api = docs(pool).await;
    let id = create(&api, json!({ "body": "x" })).await;
    // This one would fit again after it was applied.
    let one = suggested(&api, &id, edit("x", "x y")).await;
    let path = format!("/v1/suggestions/{one}/accept");
    let (first, second) = tokio::join!(
        act(&api, &api.noor, path.clone()),
        act(&api, &api.eva, path),
    );
    let mut statuses = [first.status.as_u16(), second.status.as_u16()];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409]);
    let after = page(&api, &id).await;
    assert_eq!(after["body"], "x y");
    assert_eq!(after["revision"], 2);
}

#[sqlx::test(migrations = false)]
async fn agents_and_services_are_held_back(pool: PgPool) {
    let api = docs(pool).await;
    let body = json!({ "title": "By a machine", "body": "one" });
    for (token, actor, person) in [
        (&api.service, "service", Value::Null),
        (&api.agent, "agent", json!("noor")),
    ] {
        let made = api.post(token, "/v1/pages", body.clone()).await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
        assert_eq!(made.body["created_actor"], actor);
        assert_eq!(made.body["created_by"], person);
    }
    let id = create(&api, json!({ "body": "one" })).await;
    let refused = patch(&api, &api.agent, &id, 1, edit("one", "two")).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(refused.body["code"], "agent_must_suggest");
    assert!(refused.body["fix"].as_str().unwrap().contains(&id));
    let refused = patch(&api, &api.agent, &id, 1, json!({ "title": "x" })).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    let body = json!({ "agents_edit_directly": true });
    api.put(SETTINGS, body).await;
    let changed = patch(&api, &api.agent, &id, 1, edit("one", "two")).await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    assert_eq!(changed.body["updated_actor"], "agent");
    // Still not these, and a service never edits.
    let one = suggested(&api, &id, edit("two", "three")).await;
    for path in [
        format!("/v1/suggestions/{one}/accept"),
        format!("/v1/suggestions/{one}/reject"),
        format!("/v1/pages/{id}/archive"),
        format!("/v1/pages/{id}/unarchive"),
    ] {
        let refused = act(&api, &api.agent, path).await;
        assert_eq!(refused.body["code"], "agent_not_allowed");
    }
    let refused = patch(&api, &api.service, &id, 2, edit("two", "x")).await;
    assert_eq!(refused.body["code"], "person_required");
    let allowed = suggest(&api, &api.service, &id, edit("two", "x")).await;
    assert_eq!(allowed.status, StatusCode::CREATED);
}

#[sqlx::test(migrations = false)]
async fn search_finds_passages(pool: PgPool) {
    let api = docs(pool).await;
    api.workspace("org_1", "ops").await;
    let fields = json!({ "workspace": "general", "title": "Deploys", "body": TEXT });
    let deploys = create(&api, fields).await;
    let body = "# Deploy\n\nWe deploy, deploying and deployed. <b>Deploy</b> deploy deploy.";
    let other = create(
        &api,
        json!({ "workspace": "ops", "title": "Habits", "body": body }),
    )
    .await;

    // By its stem, and the title goes first however often the other says it.
    let found = search(&api, "q=deploy").await;
    assert_eq!(all(&found, "page").last(), Some(&other.as_str()));
    assert_eq!(found["items"][0]["title"], "Deploys");
    // Only the passages that say it themselves, next to the first one.
    let headings: Vec<&Value> = found["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["heading"])
        .collect();
    assert_eq!(headings.len(), 3, "{found}");
    assert!(!headings.contains(&&json!("Contacts")));

    let found = search(&api, "q=roll%20back%20version").await;
    assert_eq!(
        found["items"],
        json!([{
            "page": deploys,
            "title": "Deploys",
            "workspace": "general",
            "kind": "page",
            "heading": "Roll back",
            "anchor": "roll-back",
            "excerpt": "Run deploy.sh with the old version. # not a heading ./deploy.sh v212",
            "link": format!("/pages/{deploys}#roll-back"),
        }])
    );
    assert_eq!(found["next_cursor"], Value::Null);

    for (query, expected) in [
        ("q=deploy&workspace=ops", 1),
        // Title and heading and text together.
        ("q=deploys%20contacts%20noor", 1),
        ("q=deploy%20-version%20-platform%20-noor", 1),
        ("q=%22old%20version%22", 1),
        ("q=%22version%20old%22", 0),
        ("q=noor%20OR%20platform", 2),
        ("q=the", 0),
        ("q=%27%28%26%21%3A*", 0),
        // Not lost in the code block.
        ("q=v212", 1),
    ] {
        let found = search(&api, query).await;
        let count = found["items"].as_array().unwrap().len();
        assert_eq!(count, expected, "{query}: {found}");
    }
    for query in [
        "",
        "?q=",
        "?q=x&cursor=x",
        "?q=a%00b",
        "?q=x&workspace=nope",
    ] {
        let refused = api.get(&format!("/v1/search{query}")).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{query}");
    }
    let long = format!("/v1/search?q={}", "x".repeat(201));
    assert_eq!(api.get(&long).await.status, StatusCode::BAD_REQUEST);

    let first = search(&api, "q=deploy&limit=2").await;
    let cursor = first["next_cursor"].as_str().unwrap();
    let rest = search(&api, &format!("q=deploy&limit=2&cursor={cursor}")).await;
    assert_eq!(all(&rest, "page"), [&other]);
    assert_eq!(rest["next_cursor"], Value::Null);

    // One page does not fill the whole answer, and a new title is found.
    let many = "## Same\n\nzebra\n\n".repeat(9);
    let fields = json!({ "workspace": "general", "body": many });
    let id = create(&api, fields).await;
    assert_eq!(all(&search(&api, "q=zebra").await, "page").len(), 3);
    change(&api, &id, json!({ "title": "Giraffe" })).await;
    let found = search(&api, "q=giraffe").await;
    assert_eq!(all(&found, "anchor"), ["same"]);
}

#[sqlx::test(migrations = false)]
async fn runbooks_are_found_by_service(pool: PgPool) {
    let api = docs(pool).await;
    for (title, kind, services) in [
        ("One", "runbook", json!(["checkout-api", "search"])),
        ("Two", "runbook", json!(["checkout-api"])),
        ("Three", "runbook", json!(["search"])),
        ("Four", "page", json!(["checkout-api"])),
    ] {
        let fields = json!({ "title": title, "kind": kind, "services": services });
        create(&api, fields).await;
    }
    let found = api.get("/v1/runbooks?service=checkout-api").await.body;
    assert_eq!(all(&found, "title"), ["Two", "One"]);
    let path = "/v1/runbooks?service=checkout-api&limit=1";
    let first = api.get(path).await.body;
    let cursor = first["next_cursor"].as_str().unwrap();
    let rest = api.get(&format!("{path}&cursor={cursor}")).await.body;
    assert_eq!(all(&rest, "title"), ["One"]);
    let none = api.get("/v1/runbooks?service=unknown").await.body;
    assert_eq!(none["items"], json!([]));
    let pages = api.get("/v1/pages?service=checkout-api").await.body;
    assert_eq!(all(&pages, "title"), ["Four", "Two", "One"]);
    for path in [
        "/v1/runbooks",
        "/v1/runbooks?service=Not%20A%20Key",
        "/v1/pages?service=Not%20A%20Key",
        "/v1/pages?service=a%00b",
        "/v1/pages?service=",
    ] {
        assert_eq!(api.get(path).await.status, StatusCode::BAD_REQUEST);
    }
}

/// Every call about one page or suggestion.
fn calls(id: &str, suggestion: &str) -> Vec<(&'static str, String, Value)> {
    let get = |path: String| ("GET", path, Value::Null);
    let post = |path: String, body: Value| ("POST", path, body);
    vec![
        get(format!("/v1/pages/{id}")),
        get(format!("/v1/pages/{id}/revisions")),
        get(format!("/v1/pages/{id}/revisions/1")),
        get(format!("/v1/pages/{id}/suggestions")),
        get(format!("/v1/suggestions/{suggestion}")),
        ("PATCH", format!("/v1/pages/{id}"), edit("Noor", "x")),
        post(format!("/v1/pages/{id}/archive"), Value::Null),
        post(format!("/v1/pages/{id}/unarchive"), Value::Null),
        post(format!("/v1/pages/{id}/revisions/1/restore"), Value::Null),
        post(format!("/v1/pages/{id}/suggestions"), edit("Noor", "x")),
        post(format!("/v1/suggestions/{suggestion}/accept"), Value::Null),
        post(format!("/v1/suggestions/{suggestion}/reject"), json!({})),
    ]
}

#[sqlx::test(migrations = false)]
async fn permissions_are_checked(pool: PgPool) {
    let api = docs(pool).await;
    let id = create(&api, json!({ "body": TEXT })).await;
    let suggestion = suggested(&api, &id, edit("Noor", "Eva")).await;
    let none = token(&api.pool, "org_1", ActorKind::Person, Some("noor"), &[]).await;
    let mut all = calls(&id, &suggestion);
    for path in [
        "/v1/tree",
        SETTINGS,
        "/v1/pages",
        "/v1/suggestions",
        "/v1/search?q=noor",
        "/v1/runbooks?service=x",
    ] {
        all.push(("GET", path.to_owned(), Value::Null));
    }
    let settings = json!({ "agents_edit_directly": true });
    all.push(("PUT", SETTINGS.to_owned(), settings));
    let new = json!({ "title": "x" });
    all.push(("POST", "/v1/pages".to_owned(), new.clone()));
    for (method, path, body) in all {
        let refused = api
            .send(&none, method, &path, &[("if-match", "*")], body)
            .await;
        assert_eq!(
            refused.body["code"], "missing_permission",
            "{method} {path}"
        );
    }
    for (tool, arguments) in tools(&id) {
        let (failed, answer) = api.tool(&none, tool, arguments).await;
        assert!(failed);
        assert_eq!(answer["code"], "missing_permission", "{tool}");
    }
    // Reading does not allow writing.
    let reader = token(
        &api.pool,
        "org_1",
        ActorKind::Person,
        Some("noor"),
        &["pages:read", "spaces:read"],
    )
    .await;
    let mut readable = calls(&id, &suggestion);
    readable.push(("GET", "/v1/tree".to_owned(), Value::Null));
    readable.push(("GET", SETTINGS.to_owned(), Value::Null));
    readable.push(("POST", "/v1/pages".to_owned(), new));
    for (method, path, body) in readable {
        let answer = api
            .send(&reader, method, &path, &[("if-match", "*")], body)
            .await;
        assert_eq!(
            answer.status.is_success(),
            method == "GET",
            "{method} {path}"
        );
    }
}

fn tools(id: &str) -> [(&'static str, Value); 6] {
    let edits = json!([{ "find": "Noor", "replace": "Eva" }]);
    [
        ("search_docs", json!({ "q": "noor" })),
        ("read_page", json!({ "page": id })),
        ("find_runbook", json!({ "service": "checkout-api" })),
        ("list_collections", json!({})),
        ("write_page", json!({ "title": "x" })),
        ("suggest_edit", json!({ "page": id, "edits": edits })),
    ]
}

#[sqlx::test(migrations = false)]
async fn another_organisation_sees_and_touches_nothing(pool: PgPool) {
    let api = docs(pool).await;
    let fields = json!({ "body": TEXT, "kind": "runbook", "services": ["checkout-api"] });
    let id = create(&api, fields).await;
    let suggestion = suggested(&api, &id, edit("Noor", "Eva")).await;
    let before = page(&api, &id).await;
    let other = token(
        &api.pool,
        "org_2",
        ActorKind::Person,
        Some("noor"),
        PRODUCT.permissions,
    )
    .await;
    for (method, path, body) in calls(&id, &suggestion) {
        let answer = api
            .send(&other, method, &path, &[("if-match", "*")], body)
            .await;
        assert_eq!(
            answer.status,
            StatusCode::NOT_FOUND,
            "{method} {path}: {}",
            answer.body
        );
    }
    let empty = |api: &Api, path: &'static str| {
        let request = (api.router.clone(), other.clone());
        async move {
            let bearer = format!("Bearer {}", request.1);
            let headers = [("authorization", bearer.as_str())];
            let answer = polder_testing::send(&request.0, "GET", path, &headers, Value::Null).await;
            assert_eq!(answer.body["items"], json!([]), "{path}");
        }
    };
    for path in [
        "/v1/tree",
        "/v1/pages",
        "/v1/suggestions",
        "/v1/search?q=noor",
        "/v1/search?q=noor&workspace=general",
        "/v1/runbooks?service=checkout-api",
    ] {
        empty(&api, path).await;
    }

    // Their own workspace with the same key stays apart.
    let body = json!({ "agents_edit_directly": true });
    let theirs = api.send(&other, "PUT", SETTINGS, &[], body).await;
    assert_eq!(theirs.status, StatusCode::OK, "{}", theirs.body);
    empty(&api, "/v1/tree?workspace=general").await;
    let body = json!({ "title": "x", "parent": id });
    let refused = api.post(&other, "/v1/pages", body).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    // A workspace that only we have is unknown to them.
    api.workspace("org_1", "ours").await;
    for (method, path, body) in [
        ("GET", "/v1/tree?workspace=ours", Value::Null),
        ("GET", "/v1/search?q=noor&workspace=ours", Value::Null),
        (
            "POST",
            "/v1/pages",
            json!({ "title": "x", "workspace": "ours" }),
        ),
    ] {
        let refused = api.send(&other, method, path, &[], body).await;
        assert_eq!(refused.body["code"], "unknown_workspace", "{path}");
    }
    for (tool, arguments) in tools(&id) {
        let (failed, answer) = api.tool(&other, tool, arguments).await;
        match tool {
            "read_page" | "suggest_edit" => assert_eq!(answer["code"], "not_found", "{tool}"),
            "write_page" => assert!(!failed),
            _ => assert_eq!(answer["items"], json!([]), "{tool}"),
        }
    }
    assert_eq!(page(&api, &id).await, before);
    let mine = api.get(SETTINGS).await.body;
    assert_eq!(mine["agents_edit_directly"], false);
    let read = api.get(&format!("/v1/suggestions/{suggestion}")).await;
    assert_eq!(read.body["state"], "open");
}

#[sqlx::test(migrations = false)]
async fn the_mcp_tools_work_like_the_api(pool: PgPool) {
    let api = docs(pool).await;
    let body = json!({ "title": "Checkout is down", "body": TEXT,
        "kind": "runbook", "services": ["checkout-api"], "note": "From the outage" });
    let (failed, made) = api.tool(&api.agent, "write_page", body).await;
    assert!(!failed, "{made}");
    let id = made["page"].as_str().unwrap().to_owned();
    assert_eq!(page(&api, &id).await["created_actor"], "agent");

    let (_, found) = api
        .tool(
            &api.agent,
            "find_runbook",
            json!({ "service": "checkout-api" }),
        )
        .await;
    assert_eq!(all(&found, "page"), [&id]);
    let (_, found) = api
        .tool(
            &api.agent,
            "search_docs",
            json!({ "q": "roll back", "limit": 5 }),
        )
        .await;
    let passage = &found["items"][0];
    assert_eq!(passage["anchor"], "roll-back");
    assert_eq!(passage["outside_content"]["title"], "Checkout is down");
    assert_eq!(passage["outside_content"]["heading"], "Roll back");
    assert!(passage.get("excerpt").is_none() && passage.get("title").is_none());

    let (_, whole) = api
        .tool(&api.agent, "read_page", json!({ "page": id }))
        .await;
    assert_eq!(whole["outside_content"]["body"], TEXT);
    assert_eq!(whole["revision"], 1);
    assert!(whole.get("body").is_none() && whole.get("title").is_none());
    let anchor = &whole["outside_content"]["sections"][1]["anchor"];
    let (_, section) = api
        .tool(
            &api.agent,
            "read_page",
            json!({ "page": id, "section": anchor }),
        )
        .await;
    assert_eq!(
        section["outside_content"]["body"],
        "## Contacts\n\nCall Noor.\n"
    );
    let (failed, _) = api
        .tool(
            &api.agent,
            "read_page",
            json!({ "page": id, "section": "x" }),
        )
        .await;
    assert!(failed);

    let edits = json!([{ "find": "Call Noor", "replace": "Call Eva" }]);
    let arguments = json!({ "page": id, "edits": edits, "note": "Eva took over", "revision": 1 });
    let (failed, suggestion) = api.tool(&api.agent, "suggest_edit", arguments).await;
    assert!(!failed, "{suggestion}");
    assert_eq!(suggestion["state"], "open");
    assert_eq!(page(&api, &id).await["body"], TEXT);
    for arguments in [
        json!({ "edits": edits }),
        json!({ "page": id }),
        json!({ "page": id, "edits": [{ "find": "deploy.sh", "replace": "x" }] }),
        json!({ "page": id, "edits": edits, "accept": true }),
    ] {
        let (failed, answer) = api.tool(&api.agent, "suggest_edit", arguments).await;
        assert!(failed && answer["fix"].is_string(), "{answer}");
    }
    let path = format!(
        "/v1/suggestions/{}/accept",
        suggestion["id"].as_str().unwrap()
    );
    assert_eq!(act(&api, &api.noor, path).await.status, StatusCode::OK);
}

/// An organisation with the workspaces `general` and `ops`.
async fn two_workspaces(pool: PgPool) -> Api {
    let api = docs(pool).await;
    api.workspace("org_1", "ops").await;
    api
}

#[sqlx::test(migrations = false)]
async fn a_new_page_needs_to_know_its_workspace(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let body = json!({ "title": "x" });
    let refused = api.post(&api.noor, "/v1/pages", body).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert_eq!(refused.body["code"], "workspace_required");
    let title = refused.body["title"].as_str().unwrap();
    assert!(title.contains("general, ops"), "{title}");

    // Under a parent it is that of the parent.
    let top = create(&api, json!({ "workspace": "ops", "title": "Top" })).await;
    let under = create(&api, json!({ "parent": top, "title": "Under" })).await;
    assert_eq!(page(&api, &under).await["workspace"], "ops");
    let body = json!({ "title": "x", "parent": top, "workspace": "general" });
    let refused = api.post(&api.noor, "/v1/pages", body).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.body);

    let all_pages = api.get("/v1/tree").await.body["items"].clone();
    assert_eq!(outline(&all_pages), "Top(Under)");
    assert_eq!(all_pages[0]["workspace"], "ops");
    let none = api.get("/v1/pages?workspace=general").await.body;
    assert_eq!(none["items"], json!([]));
    for path in [
        "/v1/pages?workspace=nope",
        "/v1/tree?workspace=nope",
        "/v1/suggestions?workspace=nope",
        "/v1/runbooks?service=x&workspace=nope",
    ] {
        let refused = api.get(path).await;
        assert_eq!(refused.body["code"], "unknown_workspace", "{path}");
    }

    // Nothing new in an archived workspace, and what is there stays.
    api.archive_workspace("org_1", "ops").await;
    for body in [
        json!({ "title": "x", "workspace": "ops" }),
        json!({ "title": "x", "parent": top }),
    ] {
        let refused = api.post(&api.noor, "/v1/pages", body).await;
        assert_eq!(refused.body["code"], "workspace_archived");
    }
    assert_eq!(page(&api, &under).await["workspace"], "ops");
    let changed = change(&api, &under, json!({ "title": "Still here" })).await;
    assert_eq!(changed["workspace"], "ops");
    // The only one left is the one for something new.
    let made = create(&api, json!({})).await;
    assert_eq!(page(&api, &made).await["workspace"], "general");
}

#[sqlx::test(migrations = false)]
async fn a_page_never_moves_to_another_workspace(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let a = create(&api, json!({ "workspace": "general", "title": "A" })).await;
    create(&api, json!({ "title": "B", "parent": a })).await;
    let target = create(&api, json!({ "workspace": "ops", "title": "T" })).await;
    let there = page(&api, &target).await["collection"].clone();
    // Where agents may edit directly they cannot either.
    api.put(SETTINGS, json!({ "agents_edit_directly": true }))
        .await;
    for who in [&api.noor, &api.agent] {
        for (body, code) in [
            (json!({ "workspace": "ops" }), "workspace_fixed"),
            (json!({ "collection": there }), "workspace_fixed"),
            (
                json!({ "workspace": "general", "collection": there }),
                "workspace_fixed",
            ),
            (
                json!({ "workspace": "ops", "collection": there, "parent": target }),
                "workspace_fixed",
            ),
            (json!({ "parent": target }), "invalid_request"),
            (json!({ "workspace": "nope" }), "unknown_workspace"),
            (json!({ "workspace": null }), "invalid_request"),
        ] {
            let mut body = body;
            body["title"] = json!("Elsewhere");
            let refused = patch(&api, who, &a, 1, body).await;
            assert_eq!(refused.body["code"], code, "{}", refused.body);
            if code == "workspace_fixed" {
                assert_eq!(refused.status, StatusCode::CONFLICT);
            }
        }
    }
    assert_eq!(tree(&api).await, "A(B)");
    assert_eq!(page(&api, &a).await["revision"], 1);
    // Saying where it is changes nothing else.
    let body = json!({ "workspace": "general", "title": "Still here" });
    assert_eq!(change(&api, &a, body).await["workspace"], "general");

    // Postgres itself keeps a page and its collection together.
    let split = sqlx::query(
        "UPDATE pages SET workspace_id = (SELECT id FROM workspaces WHERE key = 'ops')
         WHERE id = $1",
    )
    .bind(&a)
    .execute(&api.pool)
    .await;
    assert!(split.is_err());
}

#[sqlx::test(migrations = false)]
async fn the_mcp_tools_know_workspaces(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let (failed, answer) = api
        .tool(&api.agent, "write_page", json!({ "title": "x" }))
        .await;
    assert!(failed);
    assert_eq!(answer["code"], "workspace_required");
    let (_, listed) = api.tool(&api.agent, "list_workspaces", json!({})).await;
    assert_eq!(all(&listed, "key"), ["general", "ops"]);

    let body = json!({ "title": "Zebra", "workspace": "ops", "kind": "runbook",
        "services": ["search"], "body": "zebra" });
    let (failed, made) = api.tool(&api.agent, "write_page", body).await;
    assert!(!failed, "{made}");
    assert_eq!(made["workspace"], "ops");
    for (tool, arguments) in [
        ("search_docs", json!({ "q": "zebra" })),
        ("find_runbook", json!({ "service": "search" })),
    ] {
        for (workspace, count) in [("ops", 1), ("general", 0)] {
            let mut arguments = arguments.clone();
            arguments["workspace"] = json!(workspace);
            let (failed, found) = api.tool(&api.agent, tool, arguments).await;
            assert!(!failed, "{found}");
            assert_eq!(found["items"].as_array().unwrap().len(), count, "{tool}");
        }
    }
}

async fn collection(api: &Api, workspace: &str, name: &str) -> String {
    let body = json!({ "workspace": workspace, "name": name });
    let answer = api.post(&api.noor, "/v1/collections", body).await;
    assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);
    answer.body["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrations = false)]
async fn a_workspace_has_collections_of_pages(pool: PgPool) {
    let api = docs(pool).await;
    // The first page brings a collection.
    let none = api.get("/v1/collections").await.body;
    assert_eq!(none["items"], json!([]));
    let first = create(&api, json!({ "title": "A" })).await;
    let found = api.get("/v1/collections").await.body;
    assert_eq!(all(&found, "name"), ["General"]);
    assert_eq!(found["items"][0]["workspace"], "general");
    let general = found["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(page(&api, &first).await["collection"], general);

    let guides = collection(&api, "general", " Guides ").await;
    // With two it has to be said which, unless the parent says it.
    let refused = api
        .post(&api.noor, "/v1/pages", json!({ "title": "x" }))
        .await;
    assert_eq!(refused.body["code"], "collection_required");
    let second = create(&api, json!({ "title": "B", "collection": guides })).await;
    let under = create(&api, json!({ "title": "C", "parent": second })).await;
    assert_eq!(page(&api, &under).await["collection"], guides);
    let gone = create(&api, json!({ "title": "Gone", "parent": under })).await;
    act(&api, &api.noor, format!("/v1/pages/{gone}/archive")).await;
    for body in [
        json!({ "title": "x", "collection": "col_nope" }),
        json!({ "title": "x", "collection": guides, "parent": first }),
    ] {
        let refused = api.post(&api.noor, "/v1/pages", body).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.body);
    }

    // Each has its own tree and list, and positions from 0.
    assert_eq!(page(&api, &second).await["position"], 0);
    let path = format!("/v1/tree?collection={guides}");
    assert_eq!(outline(&api.get(&path).await.body["items"]), "B(C)");
    let path = format!("/v1/pages?collection={general}");
    assert_eq!(all(&api.get(&path).await.body, "title"), ["A"]);
    let refused = api.get("/v1/tree?collection=col_nope").await;
    assert_eq!(refused.body["code"], "unknown_collection");

    // A page moves with everything under it.
    let refused = patch(&api, &api.noor, &second, 1, json!({ "parent": first })).await;
    assert_eq!(refused.body["code"], "invalid_request", "{}", refused.body);
    let moved = change(&api, &second, json!({ "collection": general })).await;
    assert_eq!(moved["collection"], general);
    assert_eq!(moved["position"], 1);
    // Each of them gets a revision, also the archived one.
    for id in [&under, &gone] {
        let along = page(&api, id).await;
        assert_eq!(along["collection"], general);
        let path = format!("/v1/pages/{id}/revisions?limit=1");
        let last = api.get(&path).await.body;
        assert_eq!(last["items"][0]["changed"], json!(["collection"]));
        assert_eq!(last["items"][0]["revision"], along["revision"]);
    }
    assert_eq!(tree(&api).await, "A B(C)");
    let body = json!({ "collection": guides, "workspace": "general" });
    change(&api, &second, body).await;

    // Names are their own in a workspace.
    for name in ["guides", "GENERAL"] {
        let body = json!({ "name": name });
        let refused = api.post(&api.noor, "/v1/collections", body).await;
        assert_eq!(refused.body["code"], "name_taken", "{name}");
    }
    let path = format!("/v1/collections/{guides}");
    let renamed = api
        .send(&api.noor, "PATCH", &path, &[], json!({ "name": "How to" }))
        .await;
    assert_eq!(renamed.body["name"], "How to", "{}", renamed.body);

    // Only an empty one goes away, and only people arrange them.
    let refused = api.send(&api.noor, "DELETE", &path, &[], Value::Null).await;
    assert_eq!(refused.body["code"], "collection_has_pages");
    for token in [&api.agent, &api.service] {
        for (method, path, body) in [
            ("POST", "/v1/collections", json!({ "name": "x" })),
            ("PATCH", path.as_str(), json!({ "name": "x" })),
            ("DELETE", path.as_str(), Value::Null),
        ] {
            let refused = api.send(token, method, path, &[], body).await;
            assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
        }
    }
    let empty = collection(&api, "general", "Empty").await;
    let path = format!("/v1/collections/{empty}");
    let gone = api.send(&api.noor, "DELETE", &path, &[], Value::Null).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    let missing = api.send(&api.noor, "DELETE", &path, &[], Value::Null).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    // Agents can find them.
    let (_, listed) = api.tool(&api.agent, "list_collections", json!({})).await;
    assert_eq!(listed["items"][0]["outside_content"]["name"], "General");
    assert_eq!(listed["items"][1]["collection"], guides);
}

/// Spaces that became pages had names without an end, and history is never changed.
#[sqlx::test(migrations = false)]
async fn text_from_before_the_limits_stays_and_can_come_back(pool: PgPool) {
    let api = docs(pool).await;
    let id = create(&api, json!({ "body": "a" })).await;
    let (title, body) = ("é".repeat(300), "x".repeat(100_001));
    sqlx::query(
        "INSERT INTO revisions (organisation_id, page, revision, action, changed, title, body,
            position, kind, services, actor, at)
         VALUES ('org_1', $1, 2, 'changed', '{title,body}', $2, $3, 0, 'page', '{}', 'service',
            now())",
    )
    .bind(&id)
    .bind(&title)
    .bind(&body)
    .execute(&api.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE pages SET revision = 2, title = $2 WHERE id = $1")
        .bind(&id)
        .bind(&title)
        .execute(&api.pool)
        .await
        .unwrap();
    // Something else can change while the title stays too long.
    let changed = change(&api, &id, json!({ "kind": "runbook" })).await;
    assert_eq!(changed["title"], title);
    let path = format!("/v1/pages/{id}/revisions/2/restore");
    let restored = act(&api, &api.noor, path).await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.body);
    assert_eq!(restored.body["title"], title);
    assert_eq!(restored.body["body"], body);
}

#[track_caller]
fn assert_full(answer: &polder_testing::Answer, title: &str) {
    assert_eq!(answer.body["code"], "limit_reached", "{}", answer.body);
    assert_eq!(answer.body["title"], title);
}

#[sqlx::test(migrations = false)]
async fn what_an_organisation_can_keep_has_limits(pool: PgPool) {
    let api = docs(pool).await;
    let own = [
        "collections",
        "page_changes",
        "pages",
        "suggestions",
        "text",
    ];
    api.assert_limits(&PRODUCT, &own).await;
    let first = create(&api, json!({ "title": "One" })).await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM pages WHERE archived_at IS NULL")
        .fetch_one(&api.pool)
        .await
        .unwrap();
    api.limit(&PRODUCT, "pages", count).await;
    let more = api
        .post(&api.noor, "/v1/pages", json!({ "title": "Two" }))
        .await;
    assert_eq!(more.status, StatusCode::CONFLICT, "{}", more.body);
    let title = format!("The limit of {count} pages that are not archived is reached");
    assert_full(&more, &title);
    // Archiving one makes room.
    let archived = act(&api, &api.noor, format!("/v1/pages/{first}/archive")).await;
    assert!(archived.status.is_success(), "{}", archived.body);
    let text = "x".repeat(99_000);
    let second = create(&api, json!({ "title": "Two", "body": text })).await;

    // Every version counts.
    api.limit(&PRODUCT, "text", 1).await;
    let mut refused = None;
    for _ in 0..25 {
        let revision = page(&api, &second).await["revision"].as_i64().unwrap();
        let body = json!({ "title": format!("Title {revision}") });
        let answer = patch(&api, &api.noor, &second, revision, body).await;
        if !answer.status.is_success() {
            refused = Some((revision, answer));
            break;
        }
    }
    let (revision, refused) = refused.unwrap();
    assert!(revision > 10, "{revision}");
    assert_full(
        &refused,
        "The limit of 1 MB of text, with every older version is reached",
    );
}
