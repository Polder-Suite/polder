#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/site.rs"]
mod site;

use std::time::Duration;

use axum::http::StatusCode;
use polder_core::auth::ActorKind;
use serde_json::{Value, json};
use site::{Site, assert_code};
use sqlx::PgPool;

impl Site {
    /// What the API and MCP say to this token.
    async fn works(&self, token: &str) -> [StatusCode; 2] {
        let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
        [
            self.with_token(token, "GET", "/v1/session", Value::Null)
                .await
                .status,
            self.with_token(token, "POST", "/mcp", ping).await.status,
        ]
    }

    async fn permissions_of(&self, token: &str) -> Value {
        let answer = self
            .with_token(token, "GET", "/v1/session", Value::Null)
            .await;
        answer.body["permissions"].clone()
    }
}

const WORKS: [StatusCode; 2] = [StatusCode::OK; 2];

#[sqlx::test(migrations = false)]
async fn a_token_follows_the_account_of_its_person(pool: PgPool) {
    let (site, _) = Site::with_people(pool).await;
    let both = ["people:read", "people:write"];
    // From the command line, for someone without an account.
    let old = site.token(ActorKind::Person, Some("eva"), &both).await;
    let service = site.token(ActorKind::Service, None, &both).await;
    assert_eq!(site.permissions_of(&old).await, json!(both));

    site.join("eva", &["people:read"]).await;
    assert_eq!(site.permissions_of(&old).await, json!(["people:read"]));
    let write = json!({ "name": "Tom" });
    let answer = site
        .with_token(&old, "PUT", "/v1/people/tom", write.clone())
        .await;
    assert_code(&answer, StatusCode::FORBIDDEN, "missing_permission");

    let agent = site
        .token(ActorKind::Agent, Some("eva"), &["people:read"])
        .await;
    site.sql(
        "UPDATE local_accounts SET permissions = '{people:write}' WHERE permissions IS NOT NULL",
    )
    .await;
    assert_eq!(site.permissions_of(&agent).await, json!([]));
    assert_eq!(site.permissions_of(&old).await, json!(["people:write"]));
    // An account that gets more does not give more to a token.
    site.sql("UPDATE local_accounts SET permissions = NULL")
        .await;
    assert_eq!(site.permissions_of(&agent).await, json!(["people:read"]));
    assert_eq!(site.permissions_of(&service).await, json!(both));
}

#[sqlx::test(migrations = false)]
async fn last_use_is_saved_once_an_hour_and_never_in_the_way(pool: PgPool) {
    let (site, _) = Site::with_people(pool).await;
    let secret = site
        .token(ActorKind::Person, Some("noor"), &["people:read"])
        .await;
    let used_at = async || -> Option<String> {
        sqlx::query_scalar("SELECT last_used_at::text FROM api_tokens")
            .fetch_one(&site.pool)
            .await
            .unwrap()
    };
    let wait_until_used = async || {
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let age: Option<bool> = sqlx::query_scalar(
                "SELECT last_used_at > now() - interval '1 minute' FROM api_tokens",
            )
            .fetch_one(&site.pool)
            .await
            .unwrap();
            if age == Some(true) {
                return;
            }
        }
        panic!("the last use was not saved");
    };

    // The request does not wait for a lock on the token.
    let mut busy = site.pool.begin().await.unwrap();
    sqlx::query("UPDATE tokens SET name = name WHERE NOT is_session")
        .execute(&mut *busy)
        .await
        .unwrap();
    let answer = tokio::time::timeout(Duration::from_secs(2), site.works(&secret));
    assert_eq!(answer.await.unwrap(), WORKS);
    busy.rollback().await.unwrap();

    assert_eq!(site.works(&secret).await, WORKS);
    wait_until_used().await;
    let first = used_at().await;
    assert_eq!(site.works(&secret).await, WORKS);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(used_at().await, first);

    site.sql("UPDATE tokens SET last_used_at = now() - interval '61 minutes'")
        .await;
    assert_eq!(site.works(&secret).await, WORKS);
    wait_until_used().await;

    // The write fails and the request does not.
    site.sql(
        "UPDATE tokens SET last_used_at = NULL;
         ALTER TABLE tokens ADD CHECK (last_used_at IS NULL)",
    )
    .await;
    assert_eq!(site.works(&secret).await, WORKS);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(site.works(&secret).await, WORKS);
    assert_eq!(used_at().await, None);
}
