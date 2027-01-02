//! Servers that share one test database, each in its own schema, and browsers.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use axum::{Router, extract::Request, http::StatusCode};
use polder_core::{
    config::{GitHubApp, OidcApp, SuiteSecret},
    server::Product,
    sign_in::SignIn,
    suite,
};
use polder_testing::{Answer, send};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};

use crate::fake_github::{GitHub, id_of};

pub const SAME_SITE: (&str, &str) = ("sec-fetch-site", "same-origin");
// Without spaces, as a real one.
pub const SECRET: &str = "a-secret-of-the-suite-for-tests-only";

pub struct Server {
    pub pool: PgPool,
    pub router: Router,
    /// Host and port.
    pub host: String,
    /// The setup code, empty when Hub needs none.
    pub code: String,
    public_url: Option<String>,
    hub_url: Option<String>,
    /// Where Hub is told that Work is.
    work_url: String,
    secret: &'static str,
    open_sign_up: bool,
    /// The GitHub of this Hub. Unused in a product.
    pub github: GitHub,
    app: Option<GitHubApp>,
    /// In place of GitHub.
    oidc: Option<OidcApp>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Server {
    async fn new(
        database: &PgPool,
        product: &'static Product,
        host: String,
        public_url: Option<String>,
        hub_url: Option<String>,
        open_sign_up: bool,
        work_url: &str,
    ) -> Self {
        let (github, app) = match product.is_hub() {
            true => {
                let (github, app) = GitHub::start().await;
                (github, Some(app))
            }
            false => (GitHub::default(), None),
        };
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
        let mut server = Self {
            code: String::new(),
            router: Router::new(),
            pool,
            host,
            public_url,
            hub_url,
            work_url: work_url.to_owned(),
            secret: SECRET,
            open_sign_up,
            github,
            app,
            oidc: None,
            task: None,
        };
        let sign_in = server.sign_in(product);
        if product.is_hub() {
            let code = sign_in.prepare_setup(&server.pool).await.unwrap();
            server.code = code.unwrap_or_default().to_owned();
        }
        server.router = (product.router)(server.pool.clone(), sign_in);
        server
    }

    fn sign_in(&self, product: &'static Product) -> Arc<SignIn> {
        let products = suite::from_lookup(product.command, |name| match name {
            "HUB_URL" => self.hub_url.clone(),
            _ if !product.is_hub() => None,
            "ON_CALL_URL" => Some("http://127.0.0.1:4000".to_owned()),
            "WORK_URL" => Some(self.work_url.clone()),
            "CATALOG_URL" => Some("http://127.0.0.1:4002".to_owned()),
            "DOCS_URL" => Some("http://127.0.0.1:4003".to_owned()),
            _ => None,
        });
        let sign_in = SignIn::with_products(product, self.public_url.clone(), products.unwrap());
        sign_in.use_suite_secret(SuiteSecret::new(self.secret).unwrap());
        if self.open_sign_up {
            sign_in.allow_sign_up();
        }
        if let Some(app) = &self.oidc {
            sign_in.use_oidc(app.clone());
        } else if let Some(app) = &self.app {
            sign_in.use_github(app.clone());
        }
        sign_in
    }

    /// Hub starts again with `OPEN_SIGN_UP`.
    pub async fn open_sign_up(&mut self) {
        self.open_sign_up = true;
        self.restart(&polder_hub::PRODUCT).await;
    }

    /// Hub starts again without `OPEN_SIGN_UP`.
    pub async fn close_sign_up(&mut self) {
        self.open_sign_up = false;
        self.restart(&polder_hub::PRODUCT).await;
    }

    /// Hub starts again with this provider in place of GitHub.
    pub async fn use_oidc(&mut self, app: OidcApp) {
        self.oidc = Some(app);
        self.restart(&polder_hub::PRODUCT).await;
    }

    /// Starts again with another `SUITE_SECRET`.
    pub async fn use_secret(&mut self, product: &'static Product, secret: &'static str) {
        self.secret = secret;
        self.restart(product).await;
    }

    /// Runs on a real port, with sign-up closed.
    pub async fn hub(database: &PgPool) -> Self {
        Self::real_hub(database, false).await
    }

    /// With `OPEN_SIGN_UP` from the start.
    pub async fn open_hub(database: &PgPool) -> Self {
        Self::real_hub(database, true).await
    }

    async fn real_hub(database: &PgPool, open_sign_up: bool) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let product = &polder_hub::PRODUCT;
        let work = "http://127.0.0.1:4001";
        let mut hub = Self::new(database, product, host, None, None, open_sign_up, work).await;
        let router = hub.router.clone();
        hub.task = Some(tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        }));
        hub
    }

    /// Hub behind a proxy with its own address. The proxy sends the address inside as the
    /// `Host`, and a wrong `X-Forwarded-Host`, so only `PUBLIC_URL` can be right.
    pub async fn hub_behind_proxy(database: &PgPool) -> Self {
        let outside = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let public_url = format!("http://{}", outside.local_addr().unwrap());
        let product = &polder_hub::PRODUCT;
        let host = "hub.railway.internal:4100".to_owned();
        let work = "https://work.acme.example";
        let mut hub = Self::new(
            database,
            product,
            host.clone(),
            Some(public_url),
            None,
            false,
            work,
        )
        .await;
        let inside = hub.router.clone();
        let proxy = Router::new().fallback(async move |mut request: Request| {
            let headers = request.headers_mut();
            headers.insert("host", host.parse().unwrap());
            headers.insert("x-forwarded-host", "evil.example".parse().unwrap());
            tower::ServiceExt::oneshot(inside, request).await.unwrap()
        });
        hub.task = Some(tokio::spawn(async move {
            axum::serve(outside, proxy).await.unwrap();
        }));
        hub
    }

    pub async fn product_behind_proxy(
        database: &PgPool,
        product: &'static Product,
        public_url: &str,
        hub: &Self,
    ) -> Self {
        let host = "0.0.0.0:4100".to_owned();
        let (own, hub) = (public_url.to_owned(), hub.address());
        Self::new(database, product, host, Some(own), Some(hub), false, "").await
    }

    /// Nothing calls a product, so it has no real port.
    pub async fn product(
        database: &PgPool,
        product: &'static Product,
        port: u16,
        hub: &Self,
    ) -> Self {
        let host = format!("127.0.0.1:{port}");
        Self::new(
            database,
            product,
            host,
            None,
            Some(hub.address()),
            false,
            "",
        )
        .await
    }

    /// For a browser.
    pub fn address(&self) -> String {
        let url = self.public_url.clone();
        url.unwrap_or_else(|| format!("http://{}", self.host))
    }

    /// Starts again with another `HUB_URL`.
    pub async fn use_hub_at(&mut self, product: &'static Product, address: &str) {
        self.hub_url = Some(address.to_owned());
        self.restart(product).await;
    }

    /// Hub starts again on another port, and so at another address.
    pub async fn move_hub(&mut self) {
        self.stop().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        self.host = listener.local_addr().unwrap().to_string();
        let router = self.router.clone();
        self.task = Some(tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        }));
    }

    /// Forgets everything that is only in memory.
    pub async fn restart(&mut self, product: &'static Product) {
        let sign_in = self.sign_in(product);
        self.router = (product.router)(self.pool.clone(), sign_in);
        if self.task.is_some() {
            self.stop().await;
            let listener = tokio::net::TcpListener::bind(&self.host).await.unwrap();
            let router = self.router.clone();
            self.task = Some(tokio::spawn(async move {
                axum::serve(listener, router).await.unwrap();
            }));
        }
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

    /// Makes a token at Hub. The product copies it at once, as it does every two minutes.
    pub async fn token(&self, hub: &Server, product: &Server, new: Value) -> Value {
        let made = self.ok(hub, "PUT", "/v1/tokens", new).await;
        self.ok(product, "POST", "/v1/hub/refresh", json!({})).await;
        made
    }

    pub async fn log_out(&self, server: &Server) {
        self.ok(server, "DELETE", "/v1/session", Value::Null).await;
    }

    /// Goes to GitHub and back, as the account there with this number. The answer is the
    /// one to `/v1/login/start` when that is refused.
    pub async fn github(&self, hub: &Server, id: i64, login: &str, start: Value) -> Answer {
        let start = self.send(hub, "POST", "/v1/login/start", start).await;
        if !start.status.is_success() {
            return start;
        }
        let back = hub.github.approve(&start.body, id, login);
        self.send(hub, "POST", "/v1/login/finish", back).await
    }

    /// The first account, in the organisation "acme".
    pub async fn set_up(&self, server: &Server, login: &str) {
        let start = json!({ "setup": { "code": server.code, "organisation": "acme" } });
        let answer = self.github(server, id_of(login), login, start).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    }

    /// Continues with GitHub. Someone new keeps the suggested name for their organisation,
    /// where Hub allows that.
    pub async fn sign_up(&self, hub: &Server, login: &str) -> Answer {
        self.sign_up_as(hub, id_of(login), login, json!({})).await
    }

    /// As [`Browser::github`], and then as [`Browser::sign_up`] when the form comes.
    pub async fn sign_up_as(&self, hub: &Server, id: i64, login: &str, start: Value) -> Answer {
        let answer = self.github(hub, id, login, start).await;
        let needed = &answer.body["organisation_needed"];
        if needed.is_null() {
            return answer;
        }
        let name = needed["suggested_name"].as_str().unwrap();
        self.name_organisation(hub, needed, name).await
    }

    /// Sends the form that someone new gets.
    pub async fn name_organisation(&self, hub: &Server, needed: &Value, name: &str) -> Answer {
        let body = json!({ "state": needed["state"], "organisation": name });
        self.send(hub, "POST", "/v1/login/organisation", body).await
    }

    /// Accepts an invitation.
    pub async fn join(&self, hub: &Server, secret: &str, login: &str) -> Answer {
        let start = json!({ "invitation": secret });
        self.github(hub, id_of(login), login, start).await
    }

    /// Makes an account for someone else and signs them in, in their own browser. Their
    /// login at GitHub is the key.
    pub async fn invite(&self, server: &Server, key: &str, role: &str) -> Browser {
        let secret = self.invitation(server, key, role).await;
        let theirs = Browser::default();
        let answer = theirs.join(server, &secret, key).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        theirs
    }

    pub async fn invitation(&self, server: &Server, key: &str, role: &str) -> String {
        let path = format!("/v1/people/{key}");
        self.ok(server, "PUT", &path, json!({ "name": key })).await;
        let path = format!("{path}/sign-in-link");
        let body = json!({ "role": role });
        let link = self.ok(server, "PUT", &path, body).await;
        link["secret"].as_str().unwrap().to_owned()
    }

    /// Does what the page `/authorize` of Hub does with its address, and returns where
    /// the browser goes next.
    pub async fn at_hub(&self, hub: &Server, url: &str) -> Answer {
        let (path, query) = url.split_once('?').unwrap();
        assert_eq!(path, format!("{}/authorize", hub.address()));
        let mut body = parse(query);
        body.remove("scope");
        self.send(hub, "PUT", "/v1/oauth/authorize", body.into())
            .await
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

    /// The id in Hub of the person with this key there.
    pub async fn subject(&self, product: &Server, key: &str) -> String {
        let people = self.get(product, "/v1/hub/people").await;
        let people = people["items"].as_array().unwrap();
        let person = people.iter().find(|person| person["key"] == key);
        person.unwrap()["subject"].as_str().unwrap().to_owned()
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
