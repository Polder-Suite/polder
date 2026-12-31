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
    accounts, audit,
    auth::{self, Actor, ActorKind, NewToken, create_token},
    config::{Config, SuiteSecret},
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

impl Product {
    /// How Hub and the other products know it, such as `on-call`.
    pub fn id(&self) -> &'static str {
        self.command.strip_prefix("polder-").unwrap_or(self.command)
    }

    /// Hub is where people sign in, so it does that by itself.
    pub fn is_hub(&self) -> bool {
        self.command == "polder-hub"
    }
}

/// Puts the product's own API under `/v1`, next to the shared parts.
///
/// [`base`] with what every product except Hub has: MCP and signing in with Polder Hub.
pub fn router<T>(pool: PgPool, sign_in: Arc<SignIn>, api: Router<PgPool>, tools: T) -> Router
where
    T: ToolServer + Clone + 'static,
{
    let mcp = Router::new()
        .route("/mcp", post(mcp_request::<T>).layer(Extension(tools)))
        // A page must not reach MCP, so a session does not work there.
        .route_layer(from_fn_with_state(pool.clone(), auth::authenticate_token));
    let api = api.merge(accounts::routes()).merge(hub::routes());
    base(pool, sign_in, api, hub::public_routes(), mcp)
}

/// People, sessions and tokens. `api` needs a session or a token, `public` checks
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
        .merge(tokens::routes())
        .route_layer(from_fn_with_state(pool.clone(), idempotency::replay))
        .route_layer(from_fn_with_state(
            (pool.clone(), sign_in.clone()),
            auth::authenticate,
        ))
        // Everything above needs a session or a token.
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
    if !matches!(
        arguments.as_slice(),
        [] | ["token", _, _, _, _] | ["sign-in", _]
    ) {
        bail!("{}", usage(product));
    }
    let config = Config::from_env()?;
    if product.is_hub() && matches!(arguments.as_slice(), ["sign-in", _]) {
        bail!("{NO_HUB_LINK}");
    }
    let pool = database::pool(config.database.clone());
    let address = match &config.public_url {
        Some(url) => url.clone(),
        None => format!("http://{}", config.listen_addr),
    };
    if !arguments.is_empty() {
        database::create_if_missing(&config.database).await?;
        database::migrate(&pool, (product.migrations)()).await?;
        let made = match arguments.as_slice() {
            ["token", workspace, kind, name, permissions] => {
                make_token(product, &pool, workspace, kind, name, permissions).await?
            }
            [_, key] => make_sign_in_link(product, &pool, &address, key).await?,
            _ => bail!("{}", usage(product)),
        };
        println!("{made}");
        return Ok(());
    }

    if product.is_hub() && config.github.is_none() {
        bail!("{}", github_missing(&address));
    }
    let products = suite::from_env(product.command)?;
    let secret = SuiteSecret::from_env()?;
    let listener = tokio::net::TcpListener::bind(config.listen_addr).await?;
    tracing::info!("{} listens on {address}", product.name);
    let sign_in = SignIn::with_products(product, config.public_url, products);
    sign_in.use_suite_secret(secret);
    if config.open_sign_up {
        sign_in.allow_sign_up();
    }
    if let Some(app) = config.github {
        sign_in.use_github(app);
    }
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
        if product.is_hub() {
            // On purpose in the log: only who runs the server can read it, and the
            // code is worthless after setup.
            if let Some(code) = sign_in.prepare_setup(&pool).await? {
                tracing::warn!(
                    "Nobody can sign in yet. Open {address} and use the setup code {code}"
                );
            }
        } else {
            hub::prepare(&sign_in);
            tokio::spawn(hub::watch_blocked(pool.clone(), sign_in.clone()));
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

/// Hub cannot sign anybody in without it. Only the names of the settings, never a value.
fn github_missing(address: &str) -> String {
    format!(
        "GITHUB_CLIENT_ID and GITHUB_CLIENT_SECRET are not set. People sign in to Polder Hub \
         with GitHub. Make an OAuth app at https://github.com/settings/developers with the \
         homepage URL {address} and the authorization callback URL {address}/github, and set \
         both. Set PUBLIC_URL when the address in the browser is another one."
    )
}

const NO_HUB_LINK: &str = "Polder Hub has no sign-in links. Make a token with the command \
    token for someone who has all permissions, and invite yourself as a new person with it. \
    See README.md.";

/// Long enough to open it, and it opens everything.
const LINK_MINUTES: i32 = 10;

fn usage(product: &Product) -> String {
    let mut usage = format!(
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
    );
    if !product.is_hub() {
        usage.push_str(&format!(
            "
  {command} sign-in <person>
      Prints a link that signs in someone with all permissions, once and within
      {LINK_MINUTES} minutes. For when Polder Hub is lost.
      person       the key of the person",
            command = product.command
        ));
    }
    usage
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

/// The way into a product for whoever runs the server, for when Hub is lost.
pub async fn make_sign_in_link(
    product: &Product,
    pool: &PgPool,
    address: &str,
    key: &str,
) -> anyhow::Result<String> {
    if product.is_hub() {
        bail!("{NO_HUB_LINK}");
    }
    let mut transaction = pool.begin().await?;
    let administrators: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT p.key, p.id, p.workspace_id FROM people p
         JOIN local_accounts a ON a.person_id = p.id
         WHERE a.permissions IS NULL ORDER BY p.key",
    )
    .fetch_all(&mut *transaction)
    .await?;
    let mut found = administrators.iter().filter(|(other, ..)| other == key);
    let (Some((_, person_id, workspace_id)), None) = (found.next(), found.next()) else {
        let keys: Vec<&str> = administrators
            .iter()
            .map(|(key, ..)| key.as_str())
            .collect();
        bail!(
            "there is no person {key:?} with all permissions. Use one of these: {}",
            keys.join(", ")
        );
    };
    let secret = auth::new_secret()?;
    sqlx::query(
        "INSERT INTO sign_in_links (person_id, hash, expires_at)
         VALUES ($1, $2, now() + make_interval(mins => $3))
         ON CONFLICT (person_id) DO UPDATE
         SET hash = excluded.hash, permissions = NULL, made_by = NULL,
             expires_at = excluded.expires_at",
    )
    .bind(person_id)
    .bind(auth::hash(&secret))
    .bind(LINK_MINUTES)
    .execute(&mut *transaction)
    .await?;
    audit::record_server(
        &mut transaction,
        workspace_id,
        "sign_in_link.made",
        key,
        json!({ "minutes": LINK_MINUTES }),
    )
    .await?;
    transaction.commit().await?;
    // After the # it never reaches the log of a server or a proxy.
    Ok(format!("{address}/sign-in-link#{secret}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hub_says_what_to_set_and_where_github_comes_back() {
        let message = github_missing("https://hub.acme.example");
        for part in [
            "GITHUB_CLIENT_ID",
            "GITHUB_CLIENT_SECRET",
            "https://hub.acme.example/github",
        ] {
            assert!(message.contains(part), "{message}");
        }
    }
}
