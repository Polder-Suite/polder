#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_core::auth::ActorKind;
use polder_docs::PRODUCT;
use polder_testing::{Answer, Api, token};
use serde_json::{Value, json};
use sqlx::PgPool;

const TEXT: &str = "Page the Platform team.\n\n## Roll back\n\nRun `deploy.sh` with the old version.\n\n```sh\n# not a heading\n./deploy.sh v212\n```\n\n## Contacts\n\nCall Noor.\n";

/// An organisation with the space `eng`.
async fn docs(pool: PgPool) -> Api {
    let api = Api::new(&PRODUCT, pool).await;
    let space = api
        .put("/v1/spaces/eng", json!({ "name": "Engineering" }))
        .await;
    assert_eq!(space.status, StatusCode::OK, "{}", space.body);
    api
}

/// Returns the id.
async fn create(api: &Api, fields: Value) -> String {
    let mut body = json!({ "space": "eng", "title": "Something" });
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
    outline(&api.get("/v1/spaces/eng/tree").await.body["items"])
}

async fn search(api: &Api, query: &str) -> Value {
    let answer = api.get(&format!("/v1/search?{query}")).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    answer.body
}

#[sqlx::test(migrations = false)]
async fn a_space_is_made_and_changed(pool: PgPool) {
    let api = docs(pool).await;
    let space = api.get("/v1/spaces/eng").await;
    assert_eq!(space.headers["etag"], "\"1\"");
    assert_eq!(space.body["agents_edit_directly"], false);
    assert_eq!(space.body["description"], Value::Null);

    let body = json!({ "name": "Eng", "description": "How we work", "agents_edit_directly": true });
    let headers = [("if-match", "\"1\"")];
    let saved = api
        .send(&api.noor, "PUT", "/v1/spaces/eng", &headers, body.clone())
        .await;
    assert_eq!(saved.headers["etag"], "\"2\"");
    let stale = api
        .send(&api.noor, "PUT", "/v1/spaces/eng", &headers, body)
        .await;
    assert_eq!(stale.status, StatusCode::PRECONDITION_FAILED);
    // What is left out stays, null clears.
    let saved = api.put("/v1/spaces/eng", json!({ "name": "Eng" })).await;
    assert_eq!(saved.body["agents_edit_directly"], true);
    assert_eq!(saved.body["description"], "How we work");
    let body = json!({ "name": "Eng", "description": null });
    let saved = api.put("/v1/spaces/eng", body).await;
    assert_eq!(saved.body["description"], Value::Null);

    api.put("/v1/spaces/ops", json!({ "name": "Ops" })).await;
    let list = api.get("/v1/spaces?limit=1").await.body;
    assert_eq!(all(&list, "key"), ["eng"]);
    let list = api.get("/v1/spaces?cursor=eng").await.body;
    assert_eq!(all(&list, "key"), ["ops"]);

    for (key, body) in [
        ("Eng", json!({ "name": "x" })),
        ("x", json!({ "name": " " })),
        ("x", json!({ "name": "x".repeat(101) })),
        ("x", json!({ "name": "x", "private": true })),
    ] {
        let refused = api.put(&format!("/v1/spaces/{key}"), body).await;
        assert!(refused.status.is_client_error(), "{key}");
    }
    for path in ["/v1/spaces/x", "/v1/spaces/x/tree"] {
        assert_eq!(api.get(path).await.status, StatusCode::NOT_FOUND);
    }
    // An agent cannot give itself more room.
    for token in [&api.agent, &api.service] {
        let body = json!({ "name": "x", "agents_edit_directly": true });
        let refused = api.send(token, "PUT", "/v1/spaces/eng", &[], body).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
    }
}

#[sqlx::test(migrations = false)]
async fn a_page_is_made_and_read(pool: PgPool) {
    let api = docs(pool).await;
    let body = json!({ "space": "eng", "title": " Checkout ", "body": "# One\r\ntext\r\n\r\n# One",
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
        json!({ "space": "nope", "title": "x" }),
        json!({ "space": "eng", "title": " " }),
        json!({ "space": "eng", "title": "x".repeat(201) }),
        json!({ "space": "eng", "title": "x", "body": "x".repeat(100_001) }),
        json!({ "space": "eng", "title": "x", "body": "a\u{0}b" }),
        json!({ "space": "eng", "title": "x", "parent": "pag_nope" }),
        json!({ "space": "eng", "title": "x", "position": -1 }),
        json!({ "space": "eng", "title": "x", "kind": "wiki" }),
        json!({ "space": "eng", "title": "x", "services": ["Not A Key"] }),
        json!({ "space": "eng", "title": "x", "services": vec!["a"; 21] }),
        json!({ "space": "eng", "title": "x", "note": "x".repeat(501) }),
        json!({ "space": "eng", "title": "x", "html": "x" }),
    ] {
        let refused = api.post(&api.noor, "/v1/pages", body.clone()).await;
        let shown: String = body.to_string().chars().take(80).collect();
        assert!(refused.status.is_client_error(), "{shown}");
        assert!(refused.body["fix"].is_string());
    }
    let headers = [("idempotency-key", "one")];
    let body = json!({ "space": "eng", "title": "Once" });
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
    let runbooks = api.get("/v1/pages?kind=runbook&space=eng").await.body;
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

    api.put("/v1/spaces/ops", json!({ "name": "Ops" })).await;
    let elsewhere = create(&api, json!({ "space": "ops" })).await;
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
    let body = json!({ "space": "eng", "title": "x", "parent": parent });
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
    let body = json!({ "space": "eng", "title": "x", "parent": b });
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
    let open = api.get("/v1/suggestions?state=open&space=eng").await.body;
    assert_eq!(all(&open, "page_title"), ["Something"]);
    let none = api.get("/v1/suggestions?space=ops").await.body;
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
    let body = json!({ "space": "eng", "title": "By a machine", "body": "one" });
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

    let body = json!({ "name": "Engineering", "agents_edit_directly": true });
    api.put("/v1/spaces/eng", body).await;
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
    api.put("/v1/spaces/ops", json!({ "name": "Ops" })).await;
    let deploys = create(&api, json!({ "title": "Deploys", "body": TEXT })).await;
    let body = "# Deploy\n\nWe deploy, deploying and deployed. <b>Deploy</b> deploy deploy.";
    let other = create(
        &api,
        json!({ "space": "ops", "title": "Habits", "body": body }),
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
            "space": "eng",
            "kind": "page",
            "heading": "Roll back",
            "anchor": "roll-back",
            "excerpt": "Run deploy.sh with the old version. # not a heading ./deploy.sh v212",
            "link": format!("/pages/{deploys}#roll-back"),
        }])
    );
    assert_eq!(found["next_cursor"], Value::Null);

    for (query, expected) in [
        ("q=deploy&space=ops", 1),
        ("q=deploy&space=nope", 0),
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
    for query in ["", "?q=", "?q=x&cursor=x", "?q=a%00b"] {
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
    let id = create(&api, json!({ "body": many })).await;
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
    for path in ["/v1/runbooks", "/v1/runbooks?service=Not%20A%20Key"] {
        assert_eq!(api.get(path).await.status, StatusCode::BAD_REQUEST);
    }
}

/// Every call about one page, suggestion or space.
fn calls(id: &str, suggestion: &str) -> Vec<(&'static str, String, Value)> {
    let get = |path: String| ("GET", path, Value::Null);
    let post = |path: String, body: Value| ("POST", path, body);
    vec![
        get("/v1/spaces/eng".to_owned()),
        get("/v1/spaces/eng/tree".to_owned()),
        get(format!("/v1/pages/{id}")),
        get(format!("/v1/pages/{id}/revisions")),
        get(format!("/v1/pages/{id}/revisions/1")),
        get(format!("/v1/pages/{id}/suggestions")),
        get(format!("/v1/suggestions/{suggestion}")),
        ("PATCH", format!("/v1/pages/{id}"), edit("Noor", "x")),
        post(
            "/v1/pages".to_owned(),
            json!({ "space": "eng", "title": "x" }),
        ),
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
        "/v1/spaces",
        "/v1/pages",
        "/v1/suggestions",
        "/v1/search?q=noor",
        "/v1/runbooks?service=x",
    ] {
        all.push(("GET", path.to_owned(), Value::Null));
    }
    let space = json!({ "name": "x" });
    all.push(("PUT", "/v1/spaces/eng".to_owned(), space));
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
    for (method, path, body) in calls(&id, &suggestion) {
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

fn tools(id: &str) -> [(&'static str, Value); 5] {
    let edits = json!([{ "find": "Noor", "replace": "Eva" }]);
    [
        ("search_docs", json!({ "q": "noor" })),
        ("read_page", json!({ "page": id })),
        ("find_runbook", json!({ "service": "checkout-api" })),
        ("write_page", json!({ "space": "eng", "title": "x" })),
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
        "/v1/spaces",
        "/v1/pages",
        "/v1/suggestions",
        "/v1/search?q=noor",
        "/v1/search?q=noor&space=eng",
        "/v1/runbooks?service=checkout-api",
    ] {
        empty(&api, path).await;
    }

    // Their own space with the same key stays apart.
    let body = json!({ "name": "Theirs", "agents_edit_directly": true });
    let theirs = api.send(&other, "PUT", "/v1/spaces/eng", &[], body).await;
    assert_eq!(theirs.body["version"], 1);
    empty(&api, "/v1/spaces/eng/tree").await;
    let body = json!({ "space": "eng", "title": "x", "parent": id });
    let refused = api.post(&other, "/v1/pages", body).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    for (tool, arguments) in tools(&id) {
        let (failed, answer) = api.tool(&other, tool, arguments).await;
        match tool {
            "read_page" | "suggest_edit" => assert_eq!(answer["code"], "not_found", "{tool}"),
            "write_page" => assert!(!failed),
            _ => assert_eq!(answer["items"], json!([]), "{tool}"),
        }
    }
    assert_eq!(page(&api, &id).await, before);
    let mine = api.get("/v1/spaces/eng").await.body;
    assert_eq!(mine["agents_edit_directly"], false);
    let read = api.get(&format!("/v1/suggestions/{suggestion}")).await;
    assert_eq!(read.body["state"], "open");
}

#[sqlx::test(migrations = false)]
async fn the_mcp_tools_work_like_the_api(pool: PgPool) {
    let api = docs(pool).await;
    let body = json!({ "space": "eng", "title": "Checkout is down", "body": TEXT,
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
