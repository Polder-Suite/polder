//! Servers that share one test database, each in its own schema, and browsers.

use std::{collections::BTreeMap, sync::Mutex};

use axum::{Router, http::StatusCode};
use polder_core::{server::Product, sign_in::SignIn};
use polder_testing::{Answer, send};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};

pub const PASSWORD: &str = "correct horse battery";
pub const LOCAL_PASSWORD: &str = "for when hub is down";
pub const SAME_SITE: (&str, &str) = ("sec-fetch-site", "same-origin");

pub struct Server {
    pub pool: PgPool,
    pub router: Router,
    /// Host and port.
    pub host: String,
    pub code: String,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Server {
    async fn new(
        database: &PgPool,
        product: &'static Product,
        host: String,
        public_url: Option<String>,
    ) -> Self {
        let schema = product.command.replace('-', "_");
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
            .execute(database)
            .await
            .unwrap();
        let options = database.connect_options().as_ref().clone();
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect_lazy_with(options.options([("search_path", schema)]));
        polder_core::database::migrate(&pool, (product.migrations)())
            .await
            .unwrap();
        let sign_in = SignIn::new(product, public_url);
        let code = sign_in.prepare_setup(&pool).await.unwrap().unwrap();
        Self {
            code: code.to_owned(),
            router: (product.router)(pool.clone(), sign_in.clone()),
            pool,
            host,
            task: None,
        }
    }

    /// Runs on a real port.
    pub async fn hub(database: &PgPool) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let mut hub = Self::new(database, &polder_hub::PRODUCT, host, None).await;
        let router = hub.router.clone();
        hub.task = Some(tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        }));
        hub
    }

    /// Nothing calls a product, so it has no real port.
    pub async fn product(database: &PgPool, product: &'static Product, port: u16) -> Self {
        Self::new(database, product, format!("127.0.0.1:{port}"), None).await
    }

    pub fn address(&self) -> String {
        format!("http://{}", self.host)
    }

    pub async fn stop(&mut self) {
        let task = self.task.take().unwrap();
        task.abort();
        task.await.unwrap_err();
    }

    pub async fn sql(&self, sql: &'static str) {
        sqlx::raw_sql(sql).execute(&self.pool).await.unwrap();
    }

    pub async fn text(&self, sql: &'static str) -> String {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }

    /// A request without cookies, as from another server.
    pub async fn call(&self, method: &str, path: &str, secret: &str, body: Value) -> Answer {
        let bearer = format!("Bearer {secret}");
        let mut headers = vec![("host", self.host.as_str())];
        if !secret.is_empty() {
            headers.push(("authorization", &bearer));
        }
        send(&self.router, method, path, &headers, body).await
    }
}

/// Keeps cookies, for all ports of a host together like a real one does.
#[derive(Default)]
pub struct Browser(Mutex<BTreeMap<String, String>>);

impl Browser {
    pub async fn send(&self, server: &Server, method: &str, path: &str, body: Value) -> Answer {
        let cookies: Vec<String> = {
            let jar = self.0.lock().unwrap();
            jar.iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect()
        };
        let cookies = cookies.join("; ");
        let headers = [
            SAME_SITE,
            ("host", server.host.as_str()),
            ("cookie", cookies.as_str()),
        ];
        let answer = send(&server.router, method, path, &headers, body).await;
        for cookie in answer.headers.get_all("set-cookie") {
            let cookie = cookie.to_str().unwrap().split(';').next().unwrap();
            let (name, value) = cookie.split_once('=').unwrap();
            let mut jar = self.0.lock().unwrap();
            jar.insert(name.to_owned(), value.to_owned());
        }
        answer
    }

    pub async fn get(&self, server: &Server, path: &str) -> Value {
        let answer = self.send(server, "GET", path, Value::Null).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        answer.body
    }

    /// Sends a change that must work.
    pub async fn ok(&self, server: &Server, method: &str, path: &str, body: Value) -> Value {
        let answer = self.send(server, method, path, body).await;
        assert!(answer.status.is_success(), "{path}: {}", answer.body);
        answer.body
    }

    pub async fn is_in(&self, server: &Server) -> bool {
        let session = self.send(server, "GET", "/v1/session", Value::Null).await;
        session.status == StatusCode::OK
    }

    pub async fn log_in(&self, server: &Server, key: &str, password: &str) -> Answer {
        let body = json!({ "key": key, "password": password });
        self.send(server, "POST", "/v1/session", body).await
    }

    pub async fn log_out(&self, server: &Server) {
        self.ok(server, "DELETE", "/v1/session", Value::Null).await;
    }

    /// The first account.
    pub async fn set_up(&self, server: &Server, key: &str) {
        let body = json!({
            "code": server.code, "workspace": "acme", "key": key, "name": key,
            "password": PASSWORD,
        });
        self.ok(server, "POST", "/v1/setup", body).await;
    }

    /// Makes an account for someone else and signs them in, in their own browser.
    pub async fn invite(&self, server: &Server, key: &str, permissions: &[&str]) -> Browser {
        let secret = self.invitation(server, key, permissions).await;
        let theirs = Browser::default();
        let body = json!({ "secret": secret, "password": PASSWORD });
        theirs
            .ok(server, "POST", "/v1/sign-in-links/use", body)
            .await;
        theirs
    }

    pub async fn invitation(&self, server: &Server, key: &str, permissions: &[&str]) -> String {
        let path = format!("/v1/people/{key}");
        self.ok(server, "PUT", &path, json!({ "name": key })).await;
        let path = format!("{path}/sign-in-link");
        let body = json!({ "permissions": permissions });
        let link = self.ok(server, "PUT", &path, body).await;
        link["secret"].as_str().unwrap().to_owned()
    }

    /// Does what the page `/authorize` or `/connect` of Hub does with its address, and
    /// returns where the browser goes next.
    pub async fn at_hub(&self, hub: &Server, url: &str) -> Answer {
        let (path, query) = url.split_once('?').unwrap();
        let body: Value = parse(query).into();
        let path = match path.strip_prefix(&hub.address()).unwrap() {
            "/authorize" => "/v1/oauth/authorize",
            "/connect" => "/v1/products/approve",
            other => panic!("{other}"),
        };
        let mut body = body;
        if path.ends_with("authorize") {
            body.as_object_mut().unwrap().remove("scope");
        }
        self.send(hub, "PUT", path, body).await
    }

    /// Does what the page `/signed-in` of a product does with its address.
    pub async fn back(&self, product: &Server, url: &str) -> Answer {
        let start = format!("{}/signed-in?", product.address());
        let query = url.strip_prefix(&start).unwrap_or_else(|| panic!("{url}"));
        let body = parse(query).into();
        self.send(product, "POST", "/v1/hub/finish", body).await
    }

    /// From a product to Hub and back.
    pub async fn round(&self, product: &Server, hub: &Server, start: Value) -> Answer {
        let at_hub = self.at_hub(hub, redirect(&start)).await;
        assert_eq!(at_hub.status, StatusCode::OK, "{}", at_hub.body);
        self.back(product, redirect(&at_hub.body)).await
    }

    pub async fn sign_in(&self, product: &Server, hub: &Server) -> Answer {
        let start = self.ok(product, "POST", "/v1/hub/sign-in", json!({})).await;
        self.round(product, hub, start).await
    }

    /// Connects a product to Hub, with someone who is an administrator of both.
    pub async fn connect(&self, product: &Server, hub: &Server) {
        let body = json!({ "address": hub.address() });
        let start = self.ok(product, "PUT", "/v1/hub/connect", body).await;
        let answer = self.round(product, hub, start).await;
        assert_eq!(answer.body["result"], "connected", "{}", answer.body);
        let answer = self.round(product, hub, answer.body).await;
        assert_eq!(answer.body["result"], "signed_in", "{}", answer.body);
    }

    /// The first account of a new product, with Hub.
    pub async fn set_up_with_hub(&self, product: &Server, hub: &Server) {
        let body = json!({
            "code": product.code, "address": hub.address(), "password": LOCAL_PASSWORD,
        });
        let start = self.ok(product, "POST", "/v1/setup/hub", body).await;
        let answer = self.round(product, hub, start).await;
        assert_eq!(answer.body["result"], "connected", "{}", answer.body);
        let answer = self.round(product, hub, answer.body).await;
        assert_eq!(answer.body["result"], "signed_in", "{}", answer.body);
    }
}

pub fn redirect(answer: &Value) -> &str {
    let url = answer["redirect"].as_str();
    url.unwrap_or_else(|| panic!("no redirect: {answer}"))
}

/// The values after the question mark of an address.
pub fn parse(query: &str) -> serde_json::Map<String, Value> {
    openidconnect::url::form_urlencoded::parse(query.as_bytes())
        .map(|(name, value)| (name.into_owned(), json!(value)))
        .collect()
}

/// An address with one value changed.
pub fn with(url: &str, name: &str, value: &str) -> String {
    let (path, query) = url.split_once('?').unwrap();
    let mut values = parse(query);
    values.insert(name.to_owned(), json!(value));
    let query = openidconnect::url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(values.iter().map(|(n, v)| (n, v.as_str().unwrap())))
        .finish();
    format!("{path}?{query}")
}

#[track_caller]
pub fn assert_code(answer: &Answer, code: &str) {
    assert_eq!(
        answer.body["code"], code,
        "{} {}",
        answer.status, answer.body
    );
}
