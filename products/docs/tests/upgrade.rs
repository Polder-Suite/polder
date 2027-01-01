//! An installation from before organisations keeps its data.
#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_docs::PRODUCT;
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
        4001,
        "INSERT INTO spaces (workspace_id, key, name) VALUES ('wsp_old', 'ops', 'Operations');
         INSERT INTO pages (id, workspace_id, space, title, body, position, kind, services,
             created_by, created_actor, created_at, updated_by, updated_actor, updated_at)
             VALUES ('pag_old', 'wsp_old', 'ops', 'Restart', 'Turn it off.', 0, 'runbook', '{}',
             'noor', 'person', now(), 'noor', 'person', now());
         INSERT INTO revisions (workspace_id, page, revision, action, changed, title, body,
             position, kind, services, person_key, actor, at)
             VALUES ('wsp_old', 'pag_old', 1, 'created', '{}', 'Restart', 'Turn it off.', 0,
             'runbook', '{}', 'noor', 'person', now());
         INSERT INTO suggestions (id, workspace_id, page, revision, edits, person_key, actor,
             created_at)
             VALUES ('sug_old', 'wsp_old', 'pag_old', 1,
             '[{\"find\": \"off\", \"replace\": \"off and on\"}]', 'noor', 'person', now());
         INSERT INTO passages (workspace_id, page, position, text, words)
             VALUES ('wsp_old', 'pag_old', 0, 'Turn it off.',
             to_tsvector('english', 'Turn it off. Restart'));",
    )
    .await;

    let api = Api::new(&PRODUCT, pool).await;
    assert_organisation_kept(&PRODUCT, &api).await;
    assert_eq!(
        read(&api, "/v1/pages/pag_old").await["body"],
        "Turn it off."
    );
    let found = read(&api, "/v1/search?q=restart").await;
    assert_eq!(found["items"][0]["page"], "pag_old");
    let history = read(&api, "/v1/pages/pag_old/revisions").await;
    // Moving under the page of the space is a revision of its own.
    assert_eq!(history["items"][0]["changed"], json!(["parent"]));
    assert_eq!(history["items"][1]["revision"], 1);
    let accept = "/v1/suggestions/sug_old/accept";
    let accepted = api.send(OLD_TOKEN, "POST", accept, &[], json!({})).await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.body);
    let page = read(&api, "/v1/pages/pag_old").await;
    assert_eq!(page["body"], "Turn it off and on.");

    // History is still permanent.
    let removed = sqlx::query("DELETE FROM revisions")
        .execute(&api.pool)
        .await;
    assert!(removed.is_err());
}

/// Spaces with pages under each other, archived pages and open suggestions, a space
/// without pages, and an organisation without spaces next to one with them.
const SPACES: &str = "
    INSERT INTO workspaces (id, name) VALUES ('wsp_two', 'two'), ('wsp_none', 'none');
    INSERT INTO spaces (workspace_id, key, name, description, agents_edit_directly) VALUES
        ('wsp_old', 'eng', 'Engineering', E'How we build/run.\\r\\nAsk Noor.', true),
        ('wsp_old', 'ops', 'Operations', NULL, false),
        ('wsp_old', 'zed', 'Engineering', NULL, true),
        ('wsp_two', 'eng', 'Theirs', NULL, true);
    INSERT INTO pages (id, workspace_id, space, title, body, parent, position, kind, services,
        created_actor, created_at, updated_actor, updated_at, archived_at) VALUES
        ('pag_a', 'wsp_old', 'eng', 'A', 'a', NULL, 0, 'page', '{}',
            'service', now(), 'service', now(), NULL),
        ('pag_b', 'wsp_old', 'eng', 'B', 'b', NULL, 1, 'page', '{}',
            'service', now(), 'service', now(), NULL),
        ('pag_a1', 'wsp_old', 'eng', 'A1', 'a1', 'pag_a', 0, 'page', '{}',
            'service', now(), 'service', now(), NULL),
        ('pag_old_top', 'wsp_old', 'eng', 'Archived', 'x', NULL, 1, 'page', '{}',
            'service', now(), 'service', now(), now()),
        ('pag_o', 'wsp_old', 'ops', 'O', 'o', NULL, 0, 'runbook', '{search}',
            'service', now(), 'service', now(), NULL),
        ('pag_t', 'wsp_two', 'eng', 'T', 't', NULL, 0, 'page', '{}',
            'service', now(), 'service', now(), NULL);
    INSERT INTO revisions (workspace_id, page, revision, action, changed, title, body, parent,
        position, kind, services, actor, at)
        SELECT workspace_id, id, 1, 'created', '{}', title, body, parent, position, kind,
            services, 'service', created_at
        FROM pages;
    INSERT INTO suggestions (id, workspace_id, page, revision, edits, person_key, actor,
        created_at)
        VALUES ('sug_b', 'wsp_old', 'pag_b', 1,
        '[{\"find\": \"b\", \"replace\": \"better\"}]', 'noor', 'person', now());
";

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

#[sqlx::test(migrations = false)]
async fn every_space_becomes_a_page(pool: PgPool) {
    before_organisations(&pool, &PRODUCT, 4001, SPACES).await;
    let api = Api::new(&PRODUCT, pool).await;
    assert_organisation_kept(&PRODUCT, &api).await;

    let tree = read(&api, "/v1/tree").await["items"].clone();
    assert_eq!(
        outline(&tree),
        "Engineering(A(A1) B) Operations(O) Engineering"
    );
    let engineering = tree[0]["id"].as_str().unwrap();
    let page = read(&api, &format!("/v1/pages/{engineering}")).await;
    assert_eq!(page["body"], "How we build/run.\nAsk Noor.");
    assert_eq!(
        (&page["position"], &page["revision"]),
        (&0.into(), &1.into())
    );
    assert_eq!(page["workspace"], "general");
    // The pages that were there are in one collection.
    let collections = read(&api, "/v1/collections?workspace=general").await;
    assert_eq!(collections["items"][0]["name"], "General");
    assert_eq!(page["collection"], collections["items"][0]["id"]);
    // The words of the new page are found, also a part of one.
    let found = read(&api, "/v1/search?q=build").await;
    assert_eq!(found["items"][0]["page"], engineering);

    // Positions stay, and moving under the page of the space is in the history.
    for (id, position) in [("pag_a", 0), ("pag_b", 1), ("pag_old_top", 1)] {
        let page = read(&api, &format!("/v1/pages/{id}")).await;
        assert_eq!(page["position"], position, "{id}");
        assert_eq!(page["parent"], engineering, "{id}");
        assert_eq!(page["revision"], 2, "{id}");
        let last = read(&api, &format!("/v1/pages/{id}/revisions/2")).await;
        assert_eq!(last["parent"], engineering, "{id}");
        assert_eq!(last["changed"], json!(["parent"]), "{id}");
    }
    // Deeper pages did not change.
    assert_eq!(read(&api, "/v1/pages/pag_a1").await["revision"], 1);
    let archived = read(&api, "/v1/pages?archived=true").await;
    assert_eq!(archived["items"][0]["id"], "pag_old_top");
    let runbooks = read(&api, "/v1/runbooks?service=search").await;
    assert_eq!(runbooks["items"][0]["id"], "pag_o");

    let accept = "/v1/suggestions/sug_b/accept";
    let accepted = api.send(OLD_TOKEN, "POST", accept, &[], json!({})).await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.body);
    assert_eq!(accepted.body["page"]["body"], "better");

    // Agents keep what they could do only where every space allowed it, and an
    // organisation without spaces gets no pages.
    let settings: Vec<(String, bool)> = sqlx::query_as(
        "SELECT organisation_id, agents_edit_directly FROM workspace_settings ORDER BY 1",
    )
    .fetch_all(&api.pool)
    .await
    .unwrap();
    assert_eq!(
        settings,
        [("wsp_old".to_owned(), false), ("wsp_two".to_owned(), true)]
    );
    let pages: Vec<(String, i64)> = sqlx::query_as(
        "SELECT o.id, count(p.id) FROM organisations o
         LEFT JOIN pages p ON p.organisation_id = o.id
         WHERE o.id IN ('wsp_two', 'wsp_none') GROUP BY o.id ORDER BY o.id",
    )
    .fetch_all(&api.pool)
    .await
    .unwrap();
    assert_eq!(
        pages,
        [("wsp_none".to_owned(), 0), ("wsp_two".to_owned(), 2)]
    );
}
