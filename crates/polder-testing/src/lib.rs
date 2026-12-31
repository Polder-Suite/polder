//! Helpers for the integration tests of the products.

#![allow(clippy::unwrap_used)]

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use polder_core::{
    auth::{self, ActorKind, NewToken, create_token},
    id,
    server::Product,
    sign_in::SignIn,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

pub struct Api {
    pub pool: PgPool,
    pub router: Router,
    pub noor: String,
    pub eva: String,
    pub agent: String,
    pub service: String,
}

pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// Null when the answer is not JSON.
    pub body: Value,
    pub text: String,
}

impl Api {
    /// A workspace with Noor and Eva, an agent for Noor and a monitoring tool.
    pub async fn new(product: &'static Product, pool: PgPool) -> Self {
        polder_core::database::migrate(&pool, (product.migrations)())
            .await
            .unwrap();
        for (id, name) in [("wsp_1", "acme"), ("wsp_2", "other")] {
            sqlx::query("INSERT INTO workspaces (id, name) VALUES ($1, $2)")
                .bind(id)
                .bind(name)
                .execute(&pool)
                .await
                .unwrap();
            for key in ["noor", "eva"] {
                sqlx::query(
                    "INSERT INTO people (id, workspace_id, key, name) VALUES ($1, $2, $3, $3)",
                )
                .bind(format!("per_{id}_{key}"))
                .bind(id)
                .bind(key)
                .execute(&pool)
                .await
                .unwrap();
            }
        }
        Self {
            noor: token(
                &pool,
                "wsp_1",
                ActorKind::Person,
                Some("noor"),
                product.permissions,
            )
            .await,
            eva: token(
                &pool,
                "wsp_1",
                ActorKind::Person,
                Some("eva"),
                product.permissions,
            )
            .await,
            agent: token(
                &pool,
                "wsp_1",
                ActorKind::Agent,
                Some("noor"),
                product.permissions,
            )
            .await,
            service: token(
                &pool,
                "wsp_1",
                ActorKind::Service,
                None,
                product.permissions,
            )
            .await,
            router: (product.router)(pool.clone(), SignIn::new(product, None)),
            pool,
        }
    }

    pub async fn send(
        &self,
        token: &str,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Value,
    ) -> Answer {
        let token = format!("Bearer {token}");
        let mut all = vec![("authorization", token.as_str())];
        all.extend(headers);
        send(&self.router, method, path, &all, body).await
    }

    pub async fn get(&self, path: &str) -> Answer {
        self.send(&self.noor, "GET", path, &[], Value::Null).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Answer {
        self.send(&self.noor, "PUT", path, &[], body).await
    }

    pub async fn post(&self, token: &str, path: &str, body: Value) -> Answer {
        self.send(token, "POST", path, &[], body).await
    }

    pub async fn tool(&self, token: &str, name: &str, arguments: Value) -> (bool, Value) {
        let params = json!({ "name": name, "arguments": arguments });
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
        let answer = self.post(token, "/mcp", body).await;
        assert_eq!(answer.status, StatusCode::OK);
        let result = &answer.body["result"];
        let text = result["content"][0]["text"].as_str().unwrap();
        (
            result["isError"].as_bool().unwrap(),
            serde_json::from_str(text).unwrap(),
        )
    }
}

/// Sends a request with only these headers, and the type of the body.
pub async fn send(
    router: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Value,
) -> Answer {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    answer(router, request.body(Body::from(body.to_string())).unwrap()).await
}

/// Sends the fields of a form, as OAuth wants it.
pub async fn send_form(router: &Router, path: &str, host: &str, form: &str) -> Answer {
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header(header::HOST, host)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    answer(router, request.body(Body::from(form.to_owned())).unwrap()).await
}

async fn answer(router: &Router, request: Request<Body>) -> Answer {
    let response = router.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap();
    Answer {
        status: parts.status,
        headers: parts.headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
        text: String::from_utf8_lossy(&body).into_owned(),
    }
}

pub async fn token(
    pool: &PgPool,
    workspace_id: &str,
    kind: ActorKind,
    person_key: Option<&str>,
    permissions: &[&str],
) -> String {
    let permissions: Vec<String> = permissions.iter().map(|p| (*p).to_owned()).collect();
    let new = NewToken {
        workspace_id,
        name: "test",
        kind,
        person_key,
        permissions: &permissions,
    };
    let mut connection = pool.acquire().await.unwrap();
    create_token(&mut connection, new).await.unwrap()
}

/// Signs someone in without Hub. Returns the secret for the cookie.
pub async fn session(pool: &PgPool, person_id: &str) -> String {
    let secret = auth::new_secret().unwrap();
    let made = sqlx::query(
        "INSERT INTO tokens (id, workspace_id, name, hash, kind, person_key, permissions,
            is_session, expires_at)
         SELECT $1, workspace_id, 'Browser session', $2, 'person', key, '{}', true,
            now() + interval '30 days'
         FROM people WHERE id = $3",
    )
    .bind(id::new("tok"))
    .bind(auth::hash(&secret))
    .bind(person_id)
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(made.rows_affected(), 1);
    secret
}
