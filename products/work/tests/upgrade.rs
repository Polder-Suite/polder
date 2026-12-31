//! An installation from before organisations keeps its data.
#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_testing::{Api, OLD_TOKEN, assert_organisation_kept, before_organisations};
use polder_work::PRODUCT;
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
        3001,
        "INSERT INTO projects (workspace_id, key, name, last_item)
             VALUES ('wsp_old', 'PAY', 'Payments', 1);
         INSERT INTO statuses (id, workspace_id, project, name, grp, position) VALUES
             ('sts_todo', 'wsp_old', 'PAY', 'To do', 'todo', 0),
             ('sts_done', 'wsp_old', 'PAY', 'Done', 'done', 1);
         INSERT INTO cycles (id, workspace_id, project, name, starts_on, ends_on)
             VALUES ('cyc_old', 'wsp_old', 'PAY', 'Week 1', '2027-01-04', '2027-01-15');
         INSERT INTO items (workspace_id, project, number, type, title, priority, assignee,
             services, cycle, status, rank, created_by, created_actor, created_at, updated_at)
             VALUES ('wsp_old', 'PAY', 1, 'task', 'Pay by card', 'high', 'noor', '{}', 'cyc_old',
             'sts_todo', 1, 'noor', 'person', now(), now());
         INSERT INTO comments (id, workspace_id, project, number, text, person_key, actor,
             created_at)
             VALUES ('com_old', 'wsp_old', 'PAY', 1, 'First', 'noor', 'person', now());
         INSERT INTO item_history (workspace_id, project, number, at, person_key, actor, kind,
             changes)
             VALUES ('wsp_old', 'PAY', 1, now(), 'noor', 'person', 'created', '{}');",
    )
    .await;

    let api = Api::new(&PRODUCT, pool).await;
    assert_organisation_kept(&PRODUCT, &api).await;
    let item = read(&api, "/v1/items/PAY-1").await;
    assert_eq!(item["title"], "Pay by card");
    assert_eq!(item["workspace"], "general");
    let projects = read(&api, "/v1/projects?workspace=general").await;
    assert_eq!(projects["items"][0]["workspace"], "general");
    let comments = read(&api, "/v1/items/PAY-1/comments").await;
    assert_eq!(comments["items"][0]["text"], "First");
    let history = read(&api, "/v1/items/PAY-1/history").await;
    assert_eq!(history["items"][0]["kind"], "created");

    // The numbers go on where they were.
    let body = json!({ "project": "PAY", "title": "Pay by bank" });
    let made = api.send(OLD_TOKEN, "POST", "/v1/items", &[], body).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["key"], "PAY-2");
}
