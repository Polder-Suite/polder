//! What every product's server and command line have in common.

use std::{future::Future, time::Duration};

use anyhow::{Context, bail};
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{from_fn_with_state, map_response},
    response::Response,
    routing::{get, post},
};
use serde_json::{Value, json};
use sqlx::{PgPool, migrate::Migrator};

use crate::{
    auth::{self, Actor, ActorKind, NewToken, create_token},
    config::Config,
    database, error, http, id, idempotency, logging,
    mcp::{self, ToolServer},
    people,
};

pub struct Product {
    /// For people, such as `Polder On-call`.
    pub name: &'static str,
    /// The name of the program.
    pub command: &'static str,
    pub permissions: &'static [&'static str],
    pub migrations: fn() -> Migrator,
    pub router: fn(PgPool) -> Router,
}

/// Puts the product's own API under `/v1`, next to the shared parts.
pub fn router<T>(pool: PgPool, api: Router<PgPool>, tools: T) -> Router
where
    T: ToolServer + Clone + 'static,
{
    let api = api
        .merge(people::routes())
        .route_layer(from_fn_with_state(pool.clone(), idempotency::replay));
    Router::new()
        .nest("/v1", api)
        .route("/mcp", post(mcp_request::<T>).layer(Extension(tools)))
        // Everything above needs a token.
        .route_layer(from_fn_with_state(pool.clone(), auth::authenticate))
        .route("/health", get(health))
        .method_not_allowed_fallback(error::unknown_method)
        .fallback(error::unknown_path)
        .layer(map_response(no_store))
        .with_state(pool)
}

/// Answers can hold private data, so nothing on the way may keep a copy.
async fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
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
pub async fn run<W>(product: Product, worker: impl FnOnce(PgPool) -> W) -> anyhow::Result<()>
where
    W: Future<Output = ()> + Send + 'static,
{
    logging::init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if !matches!(arguments.as_slice(), [] | ["token", _, _, _, _]) {
        bail!("{}", usage(&product));
    }
    let config = Config::from_env()?;
    let pool = database::pool(config.database.clone());
    if let ["token", workspace, kind, name, permissions] = arguments.as_slice() {
        database::migrate(&pool, (product.migrations)()).await?;
        let token = make_token(&product, &pool, workspace, kind, name, permissions).await?;
        println!("{token}");
        return Ok(());
    }

    let listener = tokio::net::TcpListener::bind(config.listen_addr).await?;
    tracing::info!(
        "{} listens on http://{}",
        product.name,
        listener.local_addr()?
    );
    let server = axum::serve(listener, (product.router)(pool.clone()));
    let worker = worker(pool.clone());
    let work = tokio::spawn(async move {
        while !database::is_reachable(&pool).await {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        database::migrate(&pool, (product.migrations)())
            .await
            .context("could not update the tables")?;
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
    sqlx::query("INSERT INTO workspaces (id, name) VALUES ($1, $2) ON CONFLICT (name) DO NOTHING")
        .bind(id::new("wsp"))
        .bind(workspace)
        .execute(&mut *transaction)
        .await?;
    let workspace_id: String = sqlx::query_scalar("SELECT id FROM workspaces WHERE name = $1")
        .bind(workspace)
        .fetch_one(&mut *transaction)
        .await?;
    let person_key = (kind != ActorKind::Service).then_some(name);
    if let Some(key) = person_key {
        http::check_key("person", key)
            .map_err(|error| anyhow::anyhow!("{}. {}", error.title, error.fix))?;
        sqlx::query(
            "INSERT INTO people (id, workspace_id, key, name) VALUES ($1, $2, $3, $3)
             ON CONFLICT (workspace_id, key) DO NOTHING",
        )
        .bind(id::new("per"))
        .bind(&workspace_id)
        .bind(key)
        .execute(&mut *transaction)
        .await?;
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
