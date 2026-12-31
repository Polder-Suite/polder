//! What every product's server and command line have in common.

use std::{future::Future, sync::Arc, time::Duration};

use anyhow::{Context, bail};
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, StatusCode, Uri},
    middleware::{from_fn_with_state, map_response},
    response::Response,
    routing::{get, post},
};
use serde_json::{Value, json};
use sqlx::{PgPool, migrate::Migrator};

use crate::{
    accounts,
    auth::{self, Actor, ActorKind, NewToken, create_token},
    config::Config,
    database, error, http, hub, idempotency, logging,
    mcp::{self, ToolServer},
    people,
    sign_in::{self, SignIn},
    suite, tokens, web,
};

pub struct Product {
    /// For people, such as `Polder On-call`.
    pub name: &'static str,
    /// The name of the program.
    pub command: &'static str,
    pub permissions: &'static [&'static str],
    pub migrations: fn() -> Migrator,
    pub router: fn(PgPool, Arc<SignIn>) -> Router,
    /// The built screens.
    pub web: web::Files,
}

/// Puts the product's own API under `/v1`, next to the shared parts.
///
/// [`base`] with what only a product has: MCP and signing in with Polder Hub.
pub fn router<T>(pool: PgPool, sign_in: Arc<SignIn>, api: Router<PgPool>, tools: T) -> Router
where
    T: ToolServer + Clone + 'static,
{
    let mcp = Router::new()
        .route("/mcp", post(mcp_request::<T>).layer(Extension(tools)))
        // A page must not reach MCP, so a session does not work there.
        .route_layer(from_fn_with_state(pool.clone(), auth::authenticate_token));
    let api = api.merge(hub::routes());
    base(pool, sign_in, api, hub::public_routes(), mcp)
}

/// People, sign-in, accounts and tokens. `api` needs a session or a token, `public` checks
/// for itself who asks, and `outside` is not under `/v1`.
pub fn base(
    pool: PgPool,
    sign_in: Arc<SignIn>,
    api: Router<PgPool>,
    public: Router<PgPool>,
    outside: Router<PgPool>,
) -> Router {
    let api = api
        .merge(people::routes())
        .merge(sign_in::routes())
        .merge(accounts::routes())
        .merge(tokens::routes())
        .route_layer(from_fn_with_state(pool.clone(), idempotency::replay))
        .route_layer(from_fn_with_state(
            (pool.clone(), sign_in.clone()),
            auth::authenticate,
        ))
        // Everything above needs a session or a token.
        .merge(sign_in::public_routes())
        .merge(accounts::public_routes())
        .merge(public)
        .layer(Extension(sign_in.clone()));
    let web = sign_in.product.web;
    outside
        .layer(Extension(sign_in))
        .nest("/v1", api)
        .route("/health", get(health))
        .method_not_allowed_fallback(error::unknown_method)
        .fallback(move |method: Method, uri: Uri| web::serve(web, method, uri))
        .layer(map_response(web::protect))
        .with_state(pool)
}

async fn mcp_request<T: ToolServer + Clone + 'static>(
    Extension(tools): Extension<T>,
    actor: Actor,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    mcp::handle(&tools, &actor, &headers, body).await
}

async fn health(State(pool): State<PgPool>) -> (StatusCode, Json<Value>) {
    if database::is_reachable(&pool).await {
        (StatusCode::OK, Json(json!({ "status": "ok" })))
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "unavailable" })),
        )
    }
}

/// Runs the program. The worker starts when the tables are ready and never returns.
pub async fn run<W>(
    product: &'static Product,
    worker: impl FnOnce(PgPool) -> W,
) -> anyhow::Result<()>
where
    W: Future<Output = ()> + Send + 'static,
{
    logging::init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if !matches!(arguments.as_slice(), [] | ["token", _, _, _, _]) {
        bail!("{}", usage(product));
    }
    let config = Config::from_env()?;
    let pool = database::pool(config.database.clone());
    if let ["token", workspace, kind, name, permissions] = arguments.as_slice() {
        database::create_if_missing(&config.database).await?;
        database::migrate(&pool, (product.migrations)()).await?;
        let token = make_token(product, &pool, workspace, kind, name, permissions).await?;
        println!("{token}");
        return Ok(());
    }

    let products = suite::from_env(product.command)?;
    let listener = tokio::net::TcpListener::bind(config.listen_addr).await?;
    let address = match &config.public_url {
        Some(url) => url.clone(),
        None => format!("http://{}", listener.local_addr()?),
    };
    tracing::info!("{} listens on {address}", product.name);
    let sign_in = SignIn::with_products(product, config.public_url, products);
    let server = axum::serve(listener, (product.router)(pool.clone(), sign_in.clone()));
    let worker = worker(pool.clone());
    let work = tokio::spawn(async move {
        loop {
            database::create_if_missing(&config.database).await?;
            if database::is_reachable(&pool).await {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        database::migrate(&pool, (product.migrations)())
            .await
            .context("could not update the tables")?;
        // On purpose in the log: only who runs the server can read it, and the
        // code is worthless after setup.
        if let Some(code) = sign_in.prepare_setup(&pool).await? {
            tracing::warn!("Nobody can sign in yet. Open {address} and use the setup code {code}");
        }
        worker.await;
        Ok(())
    });
    // When either one stops, the whole process stops, so that it gets restarted.
    tokio::select! {
        result = server => result.context("the server stopped"),
        result = work => result.context("the worker stopped")?,
    }
}

fn usage(product: &Product) -> String {
    format!(
        "usage:
  {command}                 start the server
  {command} token <workspace> <kind> <name> <permissions>
      Makes a token, and the workspace if it is new.
      kind         person, agent or service
      name         the key of a person, or a name for the service
      permissions  all, or some of these separated by commas:
                   {permissions}",
        command = product.command,
        permissions = product.permissions.join(",")
    )
}

async fn make_token(
    product: &Product,
    pool: &PgPool,
    workspace: &str,
    kind: &str,
    name: &str,
    permissions: &str,
) -> anyhow::Result<String> {
    let kind = match kind {
        "person" => ActorKind::Person,
        "agent" => ActorKind::Agent,
        "service" => ActorKind::Service,
        _ => bail!("{}", usage(product)),
    };
    let permissions: Vec<String> = if permissions == "all" {
        product
            .permissions
            .iter()
            .map(|p| (*p).to_owned())
            .collect()
    } else {
        permissions.split(',').map(str::to_owned).collect()
    };
    if let Some(unknown) = permissions
        .iter()
        .find(|p| !product.permissions.contains(&p.as_str()))
    {
        bail!("there is no permission {unknown:?}\n{}", usage(product));
    }
    let mut transaction = pool.begin().await?;
    let workspace_id = people::ensure_workspace(&mut transaction, workspace).await?;
    let person_key = (kind != ActorKind::Service).then_some(name);
    if let Some(key) = person_key {
        http::check_key("person", key)
            .map_err(|error| anyhow::anyhow!("{}. {}", error.title, error.fix))?;
        people::ensure_person(&mut transaction, &workspace_id, key).await?;
    }
    let new = NewToken {
        workspace_id: &workspace_id,
        name,
        kind,
        person_key,
        permissions: &permissions,
    };
    let token = create_token(&mut transaction, new).await?;
    transaction.commit().await?;
    Ok(token)
}
