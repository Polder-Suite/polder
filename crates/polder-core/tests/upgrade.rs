//! A database of the version before Polder Hub, with people in it.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/site.rs"]
#[allow(dead_code)]
mod site;

use axum::http::StatusCode;
use polder_testing::send;
use serde_json::{Value, json};
use site::{PASSWORD, Site};
use sqlx::PgPool;

const HUB: i64 = 5;

#[sqlx::test(migrations = false)]
async fn accounts_sessions_tokens_and_invitations_keep_working(pool: PgPool) {
    let mut before = sqlx::migrate!();
    before.migrations = before
        .iter()
        .filter(|migration| migration.version < HUB)
        .cloned()
        .collect();
    assert_eq!(before.iter().count(), 4);
    before.run(&pool).await.unwrap();
    // The secrets are "session", "token" and "invitation", and the hash is of PASSWORD.
    let hash = "$argon2id$v=19$m=19456,t=2,p=1$gFjTbzcqek0GWE4rpwdsLg$IEMbcjBMxFGCjMpzzit5imeGYxekuGonlndLSOI2VIo";
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_1', 'acme');
         INSERT INTO people (id, workspace_id, key, name) VALUES
            ('per_1', 'wsp_1', 'noor', 'Noor'), ('per_2', 'wsp_1', 'eva', 'Eva'),
            ('per_3', 'wsp_1', 'tom', 'Tom');
         INSERT INTO local_accounts (person_id, password_hash, permissions) VALUES
            ('per_1', '{hash}', NULL), ('per_2', '{hash}', '{{people:read}}');
         INSERT INTO tokens (id, workspace_id, name, hash, kind, person_key, permissions,
            is_session, expires_at) VALUES
            ('tok_1', 'wsp_1', 'Browser session', sha256('session'), 'person', 'noor',
                '{{people:read}}', true, now() + interval '1 day'),
            ('tok_2', 'wsp_1', 'script', sha256('token'), 'agent', 'eva',
                '{{people:read}}', false, NULL);
         INSERT INTO sign_in_links (person_id, hash, is_reset, permissions, made_by, expires_at)
            VALUES ('per_3', sha256('invitation'), false, '{{people:read}}', 'per_1',
                now() + interval '1 day');"
    )))
    .execute(&pool)
    .await
    .unwrap();

    let site = Site::new(pool).await;
    assert_eq!(site.code, "", "setup is done already");
    assert_eq!(site.log_in("", PASSWORD).await.status, StatusCode::OK);
    let login = json!({ "key": "eva", "password": PASSWORD });
    let answer = site.send("POST", "/v1/session", "", login).await;
    assert_eq!(answer.body["permissions"], json!(["people:read"]));

    let cookie = "polder-test=session";
    let session = site.send("GET", "/v1/session", cookie, Value::Null).await;
    assert_eq!(session.body["person"]["key"], "noor");
    let headers = [("authorization", "Bearer token")];
    let people = send(&site.router, "GET", "/v1/people", &headers, Value::Null).await;
    let people = people.body["items"].as_array().unwrap().clone();
    let states: Vec<&Value> = people.iter().map(|person| &person["sign_in"]).collect();
    assert_eq!(states, ["active", "active", "invited"]);

    let link = json!({ "secret": "invitation", "password": PASSWORD });
    let answer = site.send("POST", "/v1/sign-in-links/use", "", link).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["person"]["key"], "tom");
}
