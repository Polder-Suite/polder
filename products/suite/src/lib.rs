//! Every Polder product in one program under one address: Polder Hub at the root and the
//! others below it, such as `/on-call`.
//!
//! Each product stays what it is when it runs alone: its own router, database and
//! background work. This only hands each request to one of them, and a product hands its
//! calls to Hub to Hub's router instead of sending them over the network.

mod setup;

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, anyhow, bail};
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{StatusCode, Uri},
    middleware::{Next, from_fn},
    response::{IntoResponse, Response},
    routing::get,
};
use polder_core::{
    auth,
    config::{Config, ConfigError, Provider, SuiteSecret, origin},
    database,
    server::{self, Product},
    sign_in::SignIn,
    suite,
};
use serde_json::{Map, json};
use sqlx::{PgPool, postgres::PgConnectOptions};
use tokio::task::JoinSet;
use tower::ServiceExt;
use tracing::{Instrument, Span};

/// Hub first, because the others need its router.
pub const PRODUCTS: [&Product; 5] = [
    &polder_hub::PRODUCT,
    &polder_on_call::PRODUCT,
    &polder_catalog::PRODUCT,
    &polder_work::PRODUCT,
    &polder_docs::PRODUCT,
];

/// For each of [`PRODUCTS`]: the variable that overrides its database, and the name the
/// database gets otherwise.
const DATABASES: [(&str, &str); 5] = [
    ("HUB_DATABASE_URL", "polder_hub"),
    ("ON_CALL_DATABASE_URL", "polder_on_call"),
    ("CATALOG_DATABASE_URL", "polder_catalog"),
    ("WORK_DATABASE_URL", "polder_work"),
    ("DOCS_DATABASE_URL", "polder_docs"),
];

const DEFAULT_LISTEN_ADDR: &str = "127.0.0.1:4100";
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// What the server is started with.
pub struct Settings {
    /// `PUBLIC_URL`, without a path or a slash at the end.
    pub public_url: String,
    pub listen_addr: SocketAddr,
    /// In the order of [`PRODUCTS`].
    pub databases: [PgConnectOptions; 5],
    /// Without one nobody can sign in, and the program only explains how to set one.
    pub provider: Option<Provider>,
    pub open_sign_up: bool,
    /// See [`polder_core::limits`].
    pub beta_limits: bool,
}

impl Settings {
    /// `lookup` finds the value of an environment variable.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let config = Config::from_lookup(|name| match name {
            "LISTEN_ADDR" => lookup(name)
                .filter(|value| !value.is_empty())
                .or_else(|| Some(DEFAULT_LISTEN_ADDR.to_owned())),
            _ => lookup(name),
        })?;
        let (public_url, databases) = places(lookup)?;
        Ok(Self {
            public_url,
            listen_addr: config.listen_addr,
            databases,
            provider: config.provider,
            open_sign_up: config.open_sign_up,
            beta_limits: config.beta_limits,
        })
    }
}

/// Where the products are: `PUBLIC_URL` and the database of each of [`PRODUCTS`]. That is
/// `DATABASE_URL` with the database name replaced, unless a product has its own variable.
/// No error repeats a value, because they hold passwords.
pub fn places(
    lookup: impl Fn(&str) -> Option<String>,
) -> anyhow::Result<(String, [PgConnectOptions; 5])> {
    let set = |name: &str| lookup(name).filter(|value| !value.is_empty());
    let public_url = set("PUBLIC_URL").ok_or_else(|| {
        anyhow!(
            "PUBLIC_URL is not set. It is the address in the browser, without a path, \
             such as https://polder.acme.example"
        )
    })?;
    let public_url = origin(&public_url).ok_or(ConfigError::InvalidAddress("PUBLIC_URL"))?;
    let parse = |name: &'static str, url: String| {
        url.parse::<PgConnectOptions>()
            .map_err(|_| ConfigError::Invalid(name))
    };
    let shared = set("DATABASE_URL").ok_or(ConfigError::Missing("DATABASE_URL"))?;
    let shared = parse("DATABASE_URL", shared)?;
    let mut databases = DATABASES.map(|(_, name)| shared.clone().database(name));
    for (options, (variable, _)) in databases.iter_mut().zip(DATABASES) {
        if let Some(url) = set(variable) {
            *options = parse(variable, url)?;
        }
    }
    for (at, options) in databases.iter().enumerate() {
        if let Some(other) = databases[..at]
            .iter()
            .position(|other| same_database(other, options))
        {
            bail!(
                "{} and {} use the same database {:?}. Give every product its own.",
                PRODUCTS[other].name,
                PRODUCTS[at].name,
                database_name(options)
            );
        }
    }
    Ok((public_url, databases))
}

/// Postgres uses the name of the user when there is no database name.
fn database_name(options: &PgConnectOptions) -> &str {
    options.get_database().unwrap_or(options.get_username())
}

fn same_database(one: &PgConnectOptions, other: &PgConnectOptions) -> bool {
    let place = |options: &PgConnectOptions| {
        (
            options.get_socket().cloned(),
            options.get_host().to_owned(),
            options.get_port(),
            database_name(options).to_owned(),
        )
    };
    place(one) == place(other)
}

/// Where a product is, with `public_url` as the address of the program.
pub fn address(product: &Product, public_url: &str) -> String {
    if product.is_hub() {
        public_url.to_owned()
    } else {
        format!("{public_url}/{}", product.id())
    }
}

/// The running products.
pub struct Suite {
    /// Answers every request.
    pub router: Router,
    /// Gets each product ready and does its background work. None of these ends.
    tasks: JoinSet<()>,
}

/// What `/health` asks about one product.
struct Health {
    id: &'static str,
    pool: PgPool,
    /// The tables are up to date.
    is_ready: Arc<AtomicBool>,
}

#[derive(Clone)]
struct Routers {
    hub: Router,
    /// By id, which is also the first part of their paths.
    products: Arc<[(&'static str, Router)]>,
}

impl Suite {
    /// Starts every product. A product whose database does not work keeps trying, while
    /// the others run. Needs a Tokio runtime.
    pub fn start(settings: Settings) -> anyhow::Result<Self> {
        let Some(provider) = settings.provider else {
            tracing::warn!("{}", server::provider_missing(&settings.public_url));
            return Ok(Self::without_provider(
                &settings.public_url,
                settings.open_sign_up,
            ));
        };
        // Hub and the products are in one program, so nobody else needs to know it, and
        // nothing that is stored depends on it.
        let secret = auth::new_secret().context("no random secret")?;
        let secret = SuiteSecret::new(secret)?;
        let mut tasks = JoinSet::new();
        let mut health = Vec::new();
        let mut hub = None;
        let mut products = Vec::new();
        for (product, options) in PRODUCTS.into_iter().zip(settings.databases) {
            let id = product.id();
            // An error, so that it is there at every log level.
            let span = tracing::error_span!("product", %id);
            tracing::info!(parent: &span, database = database_name(&options), "Starting");
            let pool = database::pool(options.clone());
            let address = address(product, &settings.public_url);
            let installed = suite::all(id, &settings.public_url);
            let sign_in = SignIn::with_products(product, Some(address.clone()), installed);
            sign_in.use_suite_secret(secret.clone());
            if settings.beta_limits {
                sign_in.limit_use();
            }
            if let Some(hub) = &hub {
                sign_in.use_local_hub(Router::clone(hub));
            } else {
                sign_in.use_provider(provider.clone());
                if settings.open_sign_up {
                    sign_in.allow_sign_up();
                }
            }
            let router = in_span((product.router)(pool.clone(), sign_in.clone()), &span);
            if product.is_hub() {
                hub = Some(router);
            } else {
                products.push((id, router));
            }
            let is_ready = Arc::new(AtomicBool::new(false));
            health.push(Health {
                id,
                pool: pool.clone(),
                is_ready: is_ready.clone(),
            });
            let run = run(product, options, pool, sign_in, address, is_ready);
            tasks.spawn(run.instrument(span));
        }
        let routers = Routers {
            hub: hub.context("Hub is not one of the products")?,
            products: products.into(),
        };
        let health: Arc<[Health]> = health.into();
        let router = Router::new()
            .route("/health", get(check_health).with_state(health))
            .fallback(dispatch)
            .with_state(routers);
        Ok(Self { router, tasks })
    }

    /// Only the page that explains how to set a provider. No product runs.
    fn without_provider(public_url: &str, open_sign_up: bool) -> Self {
        let mut tasks = JoinSet::new();
        // So that `failed` does not return.
        tasks.spawn(std::future::pending());
        Self {
            router: setup::router(public_url, open_sign_up),
            tasks,
        }
    }

    /// Returns only when the work of a product stopped, which is a bug. The program must
    /// stop then, so that it gets restarted: a worker that is gone would page nobody.
    pub async fn failed(&mut self) -> anyhow::Result<()> {
        match self.tasks.join_next().await {
            Some(Err(error)) => Err(error).context("the worker stopped"),
            _ => bail!("the worker stopped"),
        }
    }
}

/// Every line in the log about a request says which product it was for.
fn in_span(router: Router, span: &Span) -> Router {
    let span = span.clone();
    router.layer(from_fn(move |request: Request, next: Next| {
        next.run(request).instrument(span.clone())
    }))
}

/// What a product does next to answering requests. Never returns.
async fn run(
    product: &'static Product,
    options: PgConnectOptions,
    pool: PgPool,
    sign_in: Arc<SignIn>,
    address: String,
    is_ready: Arc<AtomicBool>,
) {
    while let Err(error) = server::prepare(product, &options, &pool).await {
        tracing::error!("The database is not ready, trying again: {error:#}");
        tokio::time::sleep(RETRY_AFTER).await;
    }
    is_ready.store(true, Ordering::Relaxed);
    while let Err(error) = server::background(product, &pool, &sign_in, &address).await {
        tracing::error!(%error, "Could not start, trying again");
        tokio::time::sleep(RETRY_AFTER).await;
    }
    if product.id() == polder_on_call::PRODUCT.id() {
        polder_on_call::work(pool).await;
    } else {
        std::future::pending::<()>().await;
    }
}

/// 200 only when every product has its tables and reaches its database.
async fn check_health(State(products): State<Arc<[Health]>>) -> Response {
    // At the same time, because each may wait for its database.
    let checks: Vec<_> = products
        .iter()
        .map(|product| {
            let (pool, is_ready) = (product.pool.clone(), product.is_ready.clone());
            let check = async move {
                is_ready.load(Ordering::Relaxed) && database::is_reachable(&pool).await
            };
            (product.id, tokio::spawn(check.in_current_span()))
        })
        .collect();
    let mut states = Map::new();
    let mut is_healthy = true;
    for (id, check) in checks {
        let is_ok = check.await.unwrap_or(false);
        is_healthy &= is_ok;
        let state = if is_ok { "ok" } else { "unavailable" };
        states.insert(id.to_owned(), json!(state));
    }
    let (code, status) = if is_healthy {
        (StatusCode::OK, "ok")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable")
    };
    (code, Json(json!({ "status": status, "products": states }))).into_response()
}

/// A request for a product goes to its router without the first part of the path. All
/// others, also unknown ones, go to Hub as they are.
async fn dispatch(State(routers): State<Routers>, mut request: Request) -> Response {
    let path = request.uri().path();
    // As it was sent: an encoded name or slash does not name a product.
    let first = path
        .strip_prefix('/')
        .and_then(|path| path.split('/').next())
        .unwrap_or_default();
    let found = routers.products.iter().find(|(id, _)| *id == first);
    let router = match found {
        Some((id, router)) => {
            let Some(uri) = without_first(request.uri(), id) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            *request.uri_mut() = uri;
            router.clone()
        }
        None => routers.hub.clone(),
    };
    let Ok(response) = router.oneshot(request).await;
    response
}

/// `/on-call/v1/events?a=b` becomes `/v1/events?a=b`, and `/on-call` becomes `/`.
fn without_first(uri: &Uri, id: &str) -> Option<Uri> {
    let rest = uri.path_and_query()?.as_str().get(id.len() + 1..)?;
    if rest.starts_with('/') {
        rest.parse().ok()
    } else {
        format!("/{rest}").parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATABASE: &str = "postgres://polder:hunter2@db.internal:5432/railway";

    fn load(set: &[(&str, &str)]) -> anyhow::Result<Settings> {
        let usual = [
            ("DATABASE_URL", DATABASE),
            ("PUBLIC_URL", "https://Polder.acme.example/"),
            ("GITHUB_CLIENT_ID", "an-id"),
            ("GITHUB_CLIENT_SECRET", "a-github-secret"),
        ];
        Settings::from_lookup(|name| {
            set.iter()
                .chain(&usual)
                .find(|(found, _)| *found == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    fn names(settings: &Settings) -> Vec<&str> {
        settings.databases.iter().map(database_name).collect()
    }

    #[test]
    fn every_product_gets_its_own_database_on_the_same_server() {
        let settings = load(&[]).unwrap();
        assert_eq!(settings.public_url, "https://polder.acme.example");
        assert_eq!(settings.listen_addr.to_string(), DEFAULT_LISTEN_ADDR);
        assert_eq!(
            names(&settings),
            [
                "polder_hub",
                "polder_on_call",
                "polder_catalog",
                "polder_work",
                "polder_docs"
            ]
        );
        for options in &settings.databases {
            assert_eq!(options.get_host(), "db.internal");
            assert_eq!(options.get_username(), "polder");
        }
    }

    #[test]
    fn a_product_can_keep_the_database_it_has() {
        let other = "postgres://old:pw@elsewhere:6000/railway";
        let settings = load(&[("HUB_DATABASE_URL", other), ("DOCS_DATABASE_URL", "")]).unwrap();
        assert_eq!(names(&settings)[0], "railway");
        assert_eq!(settings.databases[0].get_host(), "elsewhere");
        assert_eq!(names(&settings)[4], "polder_docs");
    }

    #[test]
    fn needs_no_provider_to_start() {
        let none = [("GITHUB_CLIENT_ID", ""), ("GITHUB_CLIENT_SECRET", "")];
        assert!(load(&none).unwrap().provider.is_none());
        assert!(load(&[]).unwrap().provider.is_some());
    }

    #[test]
    fn refuses_one_database_for_two_products_and_wrong_settings() {
        for set in [
            vec![
                ("HUB_DATABASE_URL", DATABASE),
                ("WORK_DATABASE_URL", DATABASE),
            ],
            vec![(
                "CATALOG_DATABASE_URL",
                "postgres://other:hunter2@db.internal/polder_docs",
            )],
            vec![("DATABASE_URL", "")],
            vec![("DOCS_DATABASE_URL", "hunter2")],
            vec![("PUBLIC_URL", "")],
            vec![("PUBLIC_URL", "https://acme.example/polder")],
            vec![("GITHUB_CLIENT_SECRET", "")],
        ] {
            let error = format!("{:#}", load(&set).err().unwrap());
            assert!(!error.contains("hunter2"), "{error}");
            assert!(!error.contains("a-github-secret"), "{error}");
        }
    }

    #[test]
    fn takes_the_name_of_the_product_off_the_path() {
        for (from, to) in [
            ("/on-call", "/"),
            ("/on-call?service=a", "/?service=a"),
            ("/on-call/", "/"),
            ("/on-call/v1/alerts?status=open", "/v1/alerts?status=open"),
            ("/on-call//v1", "//v1"),
        ] {
            let found = without_first(&from.parse().unwrap(), "on-call").unwrap();
            assert_eq!(found.to_string(), to, "{from}");
        }
    }
}
