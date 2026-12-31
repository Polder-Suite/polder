//! A running product with nobody in it yet.

use std::sync::Arc;

use axum::{Router, http::StatusCode};
use polder_core::sign_in::SignIn;
use polder_testing::{Answer, send};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::PRODUCT;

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

    // Not every test file uses it.
    #[allow(dead_code)]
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
