//! A product of the version before Hub, with people in it.

use polder_testing::send;
use serde_json::{Value, json};
use sqlx::{PgPool, migrate::Migrator};

use crate::{
    product::WORK,
    world::{Browser, PASSWORD, Server},
};

const HUB: i64 = 5;

#[sqlx::test(migrations = false)]
async fn accounts_sessions_and_tokens_keep_working(pool: PgPool) {
    let hub = Server::hub(&pool).await;
    // Everything of polder-core before Hub.
    let core = std::path::Path::new("../../crates/polder-core/migrations");
    let mut before = Migrator::new(core).await.unwrap();
    before.migrations = before
        .iter()
        .filter(|migration| migration.version < HUB)
        .cloned()
        .collect();
    assert_eq!(before.iter().count(), 4);
    let work = Server::product_after(&pool, &WORK, 4001, &hub, async |pool| {
        before.run(pool).await.unwrap();
        // The secrets are "session", "token" and "invitation".
        sqlx::raw_sql(include_str!("before_hub.sql"))
            .execute(pool)
            .await
            .unwrap();
    })
    .await;

    // Without Hub nobody has to do anything: who is in stays in.
    let cookie = [
        ("cookie", "test-work=session"),
        ("sec-fetch-site", "same-origin"),
    ];
    let session = send(&work.router, "GET", "/v1/session", &cookie, Value::Null).await;
    assert_eq!(session.body["person"]["key"], "noor");
    let people = work.call("GET", "/v1/people", "token", Value::Null).await;
    let people = people.body["items"].as_array().unwrap().clone();
    let states: Vec<&Value> = people.iter().map(|person| &person["sign_in"]).collect();
    // Invitations come from Hub now, so the old one is gone.
    assert_eq!(states, ["active", "active", "none"]);

    let noor = Browser::default();
    noor.set_up(&hub, "noor-in-hub").await;
    let login = json!({ "key": "noor", "password": PASSWORD });
    let start = noor.ok(&work, "POST", "/v1/hub/connect", login).await;
    let connected = noor.round(&work, &hub, start).await;
    let session = &connected.body["session"];
    assert_eq!(session["person"], json!({ "key": "noor", "name": "Noor" }));
    assert_eq!(session["permissions"], json!(WORK.permissions));

    let eva = noor.invite(&hub, "eva-in-hub", &["products:use"]).await;
    let unknown = eva.sign_in(&work, &hub).await;
    let claim = json!({ "state": unknown.body["state"], "key": "eva", "password": PASSWORD });
    let answer = eva.ok(&work, "POST", "/v1/hub/claim-account", claim).await;
    assert_eq!(answer["session"]["person"]["key"], "eva");
    assert_eq!(answer["session"]["permissions"], json!(["people:read"]));

    // What was there before is still there, and still works.
    let session = send(&work.router, "GET", "/v1/session", &cookie, Value::Null).await;
    assert_eq!(session.status, 200);
    let answer = work.call("GET", "/v1/people", "token", Value::Null).await;
    assert_eq!(answer.status, 200);
    let history = "SELECT string_agg(action || ' ' || token_id, ', ') FROM audit_log
         WHERE action = 'person.saved'";
    assert_eq!(work.text(history).await, "person.saved tok_1");
    let left = "SELECT count(password_hash)::text FROM local_accounts";
    assert_eq!(work.text(left).await, "0");
}
