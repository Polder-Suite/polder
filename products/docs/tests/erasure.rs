//! Deleting an account or an organisation, in Docs.
#![allow(clippy::unwrap_used)]

use polder_docs::PRODUCT;
use polder_testing::{Api, LEAVER};
use serde_json::{Value, json};
use sqlx::PgPool;

/// Typed by someone, so it stays.
const TYPED: &str = "Call luuk first.";

async fn ok(api: &Api, token: &str, method: &str, path: &str, body: Value) -> Value {
    let answer = api.send(token, method, path, &[], body).await;
    assert!(answer.status.is_success(), "{path}: {}", answer.body);
    answer.body
}

/// A page by Luuk with a suggestion of each, decided by the other. Returns its id.
async fn docs(pool: PgPool) -> (Api, String) {
    let api = Api::new(&PRODUCT, pool).await;
    let luuk = api.add_leaver(&PRODUCT).await;
    let page = json!({ "title": "Runbook", "body": TYPED, "kind": "runbook" });
    let page = ok(&api, &luuk, "POST", "/v1/pages", page).await;
    let page = page["id"].as_str().unwrap().to_owned();
    let path = format!("/v1/pages/{page}/suggestions");
    for (writer, decider, word) in [(&luuk, &api.noor, "Call"), (&api.noor, &luuk, "first")] {
        let edits = json!({ "edits": [{ "find": word, "replace": word.to_uppercase() }] });
        let made = ok(&api, writer, "POST", &path, edits).await;
        let id = made["id"].as_str().unwrap();
        let accept = format!("/v1/suggestions/{id}/accept");
        ok(&api, decider, "POST", &accept, json!({})).await;
    }
    (api, page)
}

#[sqlx::test(migrations = false)]
async fn pages_and_their_history_stay_without_the_name(pool: PgPool) {
    let (api, page) = docs(pool).await;
    api.delete_account(&PRODUCT, LEAVER).await;

    // The text before the first edit, and the text after the edits.
    // The last one is that text in the search index.
    let typed = [TYPED, "CALL luuk first.", "CALL luuk FIRST.", "'luuk':3"];
    assert_eq!(api.naming_the_leaver(&typed).await, []);
    let read = api.get(&format!("/v1/pages/{page}")).await.body;
    assert_eq!(read["body"], "CALL luuk FIRST.");
    let revisions = api.get(&format!("/v1/pages/{page}/revisions")).await.body;
    let revisions = revisions["items"].as_array().unwrap();
    assert_eq!(revisions.len(), 3);
    assert_eq!(revisions[2]["person"], "deleted-person");
    let found = api.get(&format!("/v1/pages/{page}/suggestions")).await.body;
    assert_eq!(found["items"][0]["decided_by"], "deleted-person");
    assert_eq!(found["items"][1]["person"], "deleted-person");
}

#[sqlx::test(migrations = false)]
async fn a_deleted_organisation_leaves_nothing(pool: PgPool) {
    let (api, _) = docs(pool).await;
    let before = api.rows().await;
    api.delete_organisation(&PRODUCT, "org_1").await;
    let after = api.rows().await;
    assert!(after.is_subset(&before));
    assert_eq!(polder_testing::naming(after.clone(), &["org_1"], &[]), []);
    assert!(polder_testing::naming(after, &["org_2"], &[]).len() > 2);
}
