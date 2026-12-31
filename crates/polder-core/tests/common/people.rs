//! A workspace with a few people. Not every test file uses all of this.
#![allow(dead_code)]

use axum::http::StatusCode;
use polder_core::auth::ActorKind;
use polder_testing::{Answer, send, token};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::site::{PASSWORD, Site, cookies};

pub const NEW_PASSWORD: &str = "another fine password";

impl Site {
    /// Noor, with all permissions, and Eva and Tom without an account.
    pub async fn with_people(pool: PgPool) -> (Self, String) {
        let site = Self::new(pool).await;
        let noor = cookies(&site.set_up().await);
        for key in ["eva", "tom"] {
            let answer = site
                .send(
                    "PUT",
                    &format!("/v1/people/{key}"),
                    &noor,
                    json!({ "name": key }),
                )
                .await;
            assert_eq!(answer.status, StatusCode::OK);
        }
        (site, noor)
    }

    pub async fn make_link(&self, cookie: &str, key: &str, body: Value) -> Answer {
        let path = format!("/v1/people/{key}/sign-in-link");
        self.send("PUT", &path, cookie, body).await
    }

    pub async fn secret(&self, cookie: &str, key: &str, body: Value) -> String {
        let answer = self.make_link(cookie, key, body).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        answer.body["secret"].as_str().unwrap().to_owned()
    }

    pub async fn look_up(&self, secret: &str) -> Answer {
        let body = json!({ "secret": secret });
        self.send("POST", "/v1/sign-in-links/look-up", "", body)
            .await
    }

    pub async fn use_link(&self, secret: &str, password: &str) -> Answer {
        let body = json!({ "secret": secret, "password": password });
        self.send("POST", "/v1/sign-in-links/use", "", body).await
    }

    /// Returns the cookie of the new account.
    pub async fn join(&self, cookie: &str, key: &str, permissions: &[&str]) -> String {
        let body = json!({ "permissions": permissions });
        let secret = self.secret(cookie, key, body).await;
        let answer = self.use_link(&secret, PASSWORD).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        cookies(&answer)
    }

    pub async fn remove(&self, cookie: &str, key: &str) -> Answer {
        let path = format!("/v1/people/{key}/sign-in");
        self.send("DELETE", &path, cookie, Value::Null).await
    }

    pub async fn log_in_as(&self, key: &str, password: &str) -> StatusCode {
        let body = json!({ "key": key, "password": password });
        self.send("POST", "/v1/session", "", body).await.status
    }

    pub async fn session(&self, cookie: &str) -> StatusCode {
        let answer = self.send("GET", "/v1/session", cookie, Value::Null).await;
        answer.status
    }

    pub async fn change_password(&self, cookie: &str, current: &str, new: &str) -> Answer {
        let body = json!({ "current_password": current, "new_password": new });
        self.send("PUT", "/v1/session/password", cookie, body).await
    }

    pub async fn sign_in_of(&self, cookie: &str, key: &str) -> Value {
        let people = self.send("GET", "/v1/people", cookie, Value::Null).await;
        let people = people.body["items"].as_array().unwrap().clone();
        people.into_iter().find(|p| p["key"] == key).unwrap()
    }

    pub async fn workspace_id(&self) -> String {
        sqlx::query_scalar("SELECT id FROM workspaces WHERE name = 'acme'")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn token(&self, kind: ActorKind, key: Option<&str>, permissions: &[&str]) -> String {
        let workspace = self.workspace_id().await;
        token(&self.pool, &workspace, kind, key, permissions).await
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
