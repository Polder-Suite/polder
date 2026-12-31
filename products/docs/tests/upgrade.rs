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
    assert_eq!(history["items"][0]["revision"], 1);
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
