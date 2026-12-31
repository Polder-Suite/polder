//! Hub on its own, with nobody in it yet, and with a few people.

use std::sync::Arc;

use axum::{Router, http::StatusCode};
use polder_core::{auth::ActorKind, sign_in::SignIn};
use polder_hub::PRODUCT;
use polder_testing::{Answer, send, token};
use serde_json::{Value, json};
use sqlx::PgPool;

pub const PASSWORD: &str = "correct horse battery";
pub const SAME_SITE: (&str, &str) = ("sec-fetch-site", "same-origin");

pub struct Site {
    pub pool: PgPool,
    pub router: Router,
    pub code: String,
}

impl Site {
    pub async fn new(pool: PgPool) -> Self {
        Self::at(pool, None).await
    }

    pub async fn at(pool: PgPool, public_url: Option<&str>) -> Self {
        polder_core::database::migrate(&pool, (PRODUCT.migrations)())
            .await
            .unwrap();
        let sign_in: Arc<SignIn> = SignIn::new(&PRODUCT, public_url.map(str::to_owned));
        let code = sign_in.prepare_setup(&pool).await.unwrap();
        Self {
            code: code.unwrap_or_default().to_owned(),
            router: (PRODUCT.router)(pool.clone(), sign_in.clone()),
            pool,
        }
    }

    pub async fn send(&self, method: &str, path: &str, cookie: &str, body: Value) -> Answer {
        let headers = [SAME_SITE, ("cookie", cookie)];
        send(&self.router, method, path, &headers, body).await
    }

    pub fn account(&self) -> Value {
        json!({
            "code": self.code,
            "workspace": "acme",
            "key": "noor",
            "name": "Noor de Vries",
            "password": PASSWORD,
        })
    }

    pub async fn set_up(&self) -> Answer {
        let answer = self.send("POST", "/v1/setup", "", self.account()).await;
        assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);
        answer
    }

    pub async fn log_in(&self, cookie: &str, password: &str) -> Answer {
        let body = json!({ "key": "noor", "password": password });
        self.send("POST", "/v1/session", cookie, body).await
    }
}

/// What a browser sends back.
pub fn cookies(answer: &Answer) -> String {
    let cookies: Vec<&str> = answer
        .headers
        .get_all("set-cookie")
        .iter()
        .map(|value| value.to_str().unwrap().split(';').next().unwrap())
        .collect();
    cookies.join("; ")
}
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
