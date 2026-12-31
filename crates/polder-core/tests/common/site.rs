//! A running product with a few people. Not every test file uses all of this.
#![allow(dead_code)]

use axum::{Router, http::StatusCode};
use polder_core::{auth::ActorKind, sign_in::SignIn};
use polder_testing::{Answer, send, session, token};
use serde_json::Value;
use sqlx::PgPool;

use crate::common::PRODUCT;

pub const SAME_SITE: (&str, &str) = ("sec-fetch-site", "same-origin");

pub struct Site {
    pub pool: PgPool,
    pub router: Router,
}

impl Site {
    /// Noor, with all permissions, and Eva and Tom without an account. Also returns the
    /// cookie of Noor.
    pub async fn with_people(pool: PgPool) -> (Self, String) {
        polder_core::database::migrate(&pool, (PRODUCT.migrations)())
            .await
            .unwrap();
        let site = Self {
            router: (PRODUCT.router)(pool.clone(), SignIn::new(&PRODUCT, None)),
            pool,
        };
        site.sql(
            "INSERT INTO workspaces (id, name) VALUES ('wsp_1', 'acme');
             INSERT INTO people (id, workspace_id, key, name) VALUES
                ('per_noor', 'wsp_1', 'noor', 'Noor de Vries'),
                ('per_eva', 'wsp_1', 'eva', 'eva'), ('per_tom', 'wsp_1', 'tom', 'tom');",
        )
        .await;
        let noor = site.join("noor", &["all"]).await;
        (site, noor)
    }

    /// Gives someone an account, as if they are known in Hub. Returns their cookie.
    pub async fn join(&self, key: &str, permissions: &[&str]) -> String {
        let names = (permissions != ["all"]).then_some(permissions);
        sqlx::query(
            "INSERT INTO local_accounts (person_id, permissions) VALUES ('per_' || $1, $2)",
        )
        .bind(key)
        .bind(names)
        .execute(&self.pool)
        .await
        .unwrap();
        // Only this says that they can sign in again.
        self.sql(
            "INSERT INTO hub_connection
                (hub_id, keys, client_id, client_secret, workspace_id)
             VALUES ('hub_1', '{\"keys\":[]}', 'prd_1', 'secret', 'wsp_1') ON CONFLICT DO NOTHING;
             INSERT INTO linked_people (person_id, hub_id, subject)
                SELECT person_id, 'hub_1', person_id FROM local_accounts ON CONFLICT DO NOTHING;",
        )
        .await;
        self.sign_in(&format!("per_{key}")).await
    }

    pub async fn sign_in(&self, person_id: &str) -> String {
        format!("polder-test={}", session(&self.pool, person_id).await)
    }

    pub async fn send(&self, method: &str, path: &str, cookie: &str, body: Value) -> Answer {
        let headers = [SAME_SITE, ("cookie", cookie)];
        send(&self.router, method, path, &headers, body).await
    }

    pub async fn remove(&self, cookie: &str, key: &str) -> Answer {
        let path = format!("/v1/people/{key}/sign-in");
        self.send("DELETE", &path, cookie, Value::Null).await
    }

    pub async fn session(&self, cookie: &str) -> StatusCode {
        let answer = self.send("GET", "/v1/session", cookie, Value::Null).await;
        answer.status
    }

    pub async fn token(&self, kind: ActorKind, key: Option<&str>, permissions: &[&str]) -> String {
        token(&self.pool, "wsp_1", kind, key, permissions).await
    }

    pub async fn with_token(&self, token: &str, method: &str, path: &str, body: Value) -> Answer {
        let token = format!("Bearer {token}");
        let headers = [("authorization", token.as_str())];
        send(&self.router, method, path, &headers, body).await
    }

    pub async fn sql(&self, sql: &'static str) {
        sqlx::raw_sql(sql).execute(&self.pool).await.unwrap();
    }
}

pub fn assert_code(answer: &Answer, status: StatusCode, code: &str) {
    assert_eq!(answer.status, status, "{}", answer.body);
    assert_eq!(answer.body["code"], code);
}
