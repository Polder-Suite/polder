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
use sqlx::{PgPool, migrate::Migrator, postgres::PgConnectOptions};
use tracing::Instrument;

use crate::{
    audit,
    auth::{self, Actor, ActorKind, NewToken, create_token},
    config::{Config, Provider, SuiteSecret},
    database,
    domain::{Key, Name},
    erasure::Erasure,
    error, hub, idempotency,
    limits::{self, Limit},
    logging,
    mcp::{self, ToolServer},
    people,
    sign_in::{self, SignIn},
    suite, theme, tokens, web, workspaces,
};

pub struct Product {
    /// For people, such as `Polder On-call`.
    pub name: &'static str,
    /// The name of the program.
    pub command: &'static str,
    pub permissions: &'static [&'static str],
    pub migrations: fn() -> Migrator,
    /// How its tables forget a person or an organisation.
    pub erasure: Erasure,
    /// Next to those that every product has.
    pub limits: &'static [Limit],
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
        .route_layer(from_fn_with_state(
            (pool.clone(), sign_in.clone()),
            auth::authenticate_token,
        ));
    let api = api.merge(hub::routes());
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
        .merge(limits::routes())
        .merge(people::routes())
        .merge(sign_in::routes())
        .merge(theme::routes())
        .merge(tokens::routes())
        .merge(workspaces::routes())
        .route_layer(from_fn_with_state(pool.clone(), idempotency::replay))
        .route_layer(from_fn_with_state(
            (pool.clone(), sign_in.clone()),
            auth::authenticate,
        ))
        // Everything above needs a session or a token.
        .merge(public)
        .layer(Extension(sign_in.clone()));
    let web = sign_in.product.web;
    let base = sign_in.base_path().to_owned();
    outside
        .layer(Extension(sign_in))
        .nest("/v1", api)
        .route("/health", get(health))
        .method_not_allowed_fallback(error::unknown_method)
        .fallback(async move |method: Method, uri: Uri| web::serve(web, &base, method, uri).await)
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
    if !arguments.is_empty() && !is_command(&arguments) {
        bail!("{}", usage(product, product.command));
    }
    let config = Config::from_env()?;
    let pool = database::pool(config.database.clone());
    let address = match &config.public_url {
        Some(url) => url.clone(),
        None => format!("http://{}", config.listen_addr),
    };
    if !arguments.is_empty() {
        let database = &config.database;
        let made = command(
            product,
            product.command,
            database,
            &pool,
            &address,
            config.provider.as_ref().map(Provider::id),
            &arguments,
        )
        .await?;
        println!("{made}");
        return Ok(());
    }

    if product.is_hub() && config.provider.is_none() {
        bail!("{}", provider_missing(&address));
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
    if config.beta_limits {
        sign_in.limit_use();
    }
    if let Some(provider) = config.provider {
        sign_in.use_provider(provider);
    }
    let server = axum::serve(listener, (product.router)(pool.clone(), sign_in.clone()));
    let worker = worker(pool.clone());
    let work = tokio::spawn(async move {
        prepare(product, &config.database, &pool).await?;
        background(product, &pool, &sign_in, &address).await?;
        worker.await;
        anyhow::Ok(())
    });
    // When either one stops, the whole process stops, so that it gets restarted.
    tokio::select! {
        result = server => result.context("the server stopped"),
        result = work => result.context("the worker stopped")?,
    }
}

/// Makes the database when it is missing, waits until Postgres answers and creates or
/// updates the tables.
pub async fn prepare(
    product: &Product,
    options: &PgConnectOptions,
    pool: &PgPool,
) -> anyhow::Result<()> {
    loop {
        database::create_if_missing(options).await?;
        if database::is_reachable(pool).await {
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    database::migrate(pool, (product.migrations)())
        .await
        .context("could not update the tables")
}

/// What happens once the tables are ready, next to the worker: the limits are set, Hub says what the first
/// person needs, and a product starts to watch Hub for blocked people and changed workspaces.
pub async fn background(
    product: &Product,
    pool: &PgPool,
    sign_in: &Arc<SignIn>,
    address: &str,
) -> Result<(), sqlx::Error> {
    limits::apply(pool, product.limits, sign_in.is_use_limited()).await?;
    if product.is_hub() {
        // On purpose in the log: only who runs the server can read it, and the
        // code is worthless after setup.
        if let Some(code) = sign_in.prepare_setup(pool).await? {
            tracing::warn!("Nobody can sign in yet. Open {address} and use the setup code {code}");
        }
    } else {
        hub::prepare(sign_in);
        let watch = hub::watch(pool.clone(), sign_in.clone());
        tokio::spawn(watch.in_current_span());
    }
    Ok(())
}

/// Whether these arguments are a command for [`command`].
pub fn is_command(arguments: &[&str]) -> bool {
    matches!(
        arguments,
        ["token", _, _, _, _]
            | ["token", _, _, _, _, "--workspace", _]
            | ["sign-in", _]
            | ["sign-in", _, _]
    )
}

/// Runs `token` or `sign-in` and returns what to print. `program` is how this product was
/// started, for the usage, `address` is where the product is and `provider` is the sign-in
/// provider of Hub, as [`Provider::id`].
pub async fn command(
    product: &Product,
    program: &str,
    options: &PgConnectOptions,
    pool: &PgPool,
    address: &str,
    provider: Option<&str>,
    arguments: &[&str],
) -> anyhow::Result<String> {
    if !is_command(arguments) {
        bail!("{}", usage(product, program));
    }
    database::create_if_missing(options).await?;
    database::migrate(pool, (product.migrations)()).await?;
    match arguments {
        ["token", organisation, kind, name, permissions, rest @ ..] => {
            let asked = TokenCommand {
                organisation,
                kind,
                name,
                permissions,
                workspace: rest.get(1).copied(),
            };
            make_token(product, program, pool, asked).await
        }
        ["sign-in", key] => make_sign_in_link(product, pool, address, provider, key, None).await,
        ["sign-in", key, organisation] => {
            make_sign_in_link(product, pool, address, provider, key, Some(organisation)).await
        }
        _ => bail!("{}", usage(product, program)),
    }
}

/// Hub cannot sign anybody in without it. Only the names of the settings, never a value.
pub fn provider_missing(address: &str) -> String {
    format!(
        "No sign-in provider is set. People sign in to Polder Hub with GitHub or with an OpenID \
         Connect provider. For GitHub, make an OAuth app at \
         https://github.com/settings/developers with the homepage URL {address} and the \
         authorization callback URL {address}/github, and set GITHUB_CLIENT_ID and \
         GITHUB_CLIENT_SECRET. For another provider, make a client there with the redirect URL \
         {address}/oidc, and set OIDC_ISSUER, OIDC_CLIENT_ID and OIDC_CLIENT_SECRET. Set \
         PUBLIC_URL when the address in the browser is another one."
    )
}

/// Long enough to open it, and it opens everything.
const LINK_MINUTES: i32 = 10;

fn usage(product: &Product, program: &str) -> String {
    let mut usage = format!(
        "usage:
  {command}                 start the server
  {command} token <organisation> <kind> <name> <permissions> [--workspace <key>]
      Makes a token, and the organisation if it is new.
      kind          person, agent or service
      name          the key of a person, or a name for the service
      permissions   all, or some of these separated by commas:
                    {permissions}
      --workspace   the one workspace of a token of a service. Without it, the
                    oldest one that is not archived",
        command = program,
        permissions = product.permissions.join(",")
    );
    let what = if product.is_hub() {
        "Prints a link for someone with all permissions and no linked GitHub account,
      to link one. It works once and within"
    } else {
        "Prints a link that signs in someone with all permissions, when Polder Hub is
      lost. It works once and within"
    };
    usage.push_str(&format!(
        "
  {command} sign-in <person> [organisation]
      {what} {LINK_MINUTES} minutes.
      person        the key of the person
      organisation  its name, when the key is in several",
        command = program
    ));
    usage
}

/// The arguments of the command `token`.
struct TokenCommand<'a> {
    organisation: &'a str,
    kind: &'a str,
    name: &'a str,
    permissions: &'a str,
    workspace: Option<&'a str>,
}

async fn make_token(
    product: &Product,
    program: &str,
    pool: &PgPool,
    asked: TokenCommand<'_>,
) -> anyhow::Result<String> {
    let TokenCommand {
        organisation,
        kind,
        name,
        permissions,
        workspace,
    } = asked;
    let kind = match kind {
        "person" => ActorKind::Person,
        "agent" => ActorKind::Agent,
        "service" => ActorKind::Service,
        _ => bail!("{}", usage(product, program)),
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
        bail!(
            "there is no permission {unknown:?}\n{}",
            usage(product, program)
        );
    }
    let organisation = Name::parse("organisation", organisation)?;
    let mut transaction = pool.begin().await?;
    let organisation_id = people::ensure_organisation(&mut transaction, &organisation).await?;
    let person_key = (kind != ActorKind::Service).then_some(name);
    if let Some(key) = person_key {
        let person = Key::parse("person", key)?;
        people::ensure_person(&mut transaction, &organisation_id, &person).await?;
        if people::is_deleted(&mut transaction, &organisation_id, key).await? {
            bail!("{key} deleted their account. Use another key");
        }
    }
    let in_workspace = kind == ActorKind::Service && !product.is_hub();
    if workspace.is_some() && !in_workspace {
        bail!("only a token of a service of a product has a workspace");
    }
    let workspace_id: Option<String> = if in_workspace {
        let found: Option<String> = sqlx::query_scalar(
            "SELECT id FROM workspaces WHERE organisation_id = $1 AND archived_at IS NULL
               AND ($2::text IS NULL OR key = $2)
             ORDER BY created_at, id LIMIT 1",
        )
        .bind(&organisation_id)
        .bind(workspace)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(found) = found else {
            bail!("there is no open workspace {}", workspace.unwrap_or("here"));
        };
        Some(found)
    } else {
        None
    };
    let new = NewToken {
        organisation_id: &organisation_id,
        name,
        kind,
        person_key,
        permissions: &permissions,
        workspace_id: workspace_id.as_deref(),
    };
    let token = create_token(&mut transaction, new).await?;
    transaction.commit().await?;
    Ok(token)
}

/// The way in for whoever runs the server. In a product it signs someone in, for when Hub
/// is lost. In Hub it is an invitation, for an account that has none linked at `provider`.
/// Without a provider, any linked account counts.
pub async fn make_sign_in_link(
    product: &Product,
    pool: &PgPool,
    address: &str,
    provider: Option<&str>,
    key: &str,
    organisation: Option<&str>,
) -> anyhow::Result<String> {
    let mut transaction = pool.begin().await?;
    // Only Hub has the tables of the second query.
    let query = if product.is_hub() {
        "SELECT p.key, p.id, p.organisation_id, o.name FROM people p
         JOIN local_accounts a ON a.person_id = p.id
         JOIN organisations o ON o.id = p.organisation_id
         WHERE a.permissions IS NULL
           AND NOT EXISTS (SELECT 1 FROM linked_accounts g WHERE g.person_id = p.id AND ($1::text IS NULL OR g.provider = $1))
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = p.id)
         ORDER BY p.key, o.name"
    } else {
        "SELECT p.key, p.id, p.organisation_id, o.name FROM people p
         JOIN local_accounts a ON a.person_id = p.id
         JOIN organisations o ON o.id = p.organisation_id
         WHERE a.permissions IS NULL ORDER BY p.key, o.name"
    };
    let mut query = sqlx::query_as(query);
    if product.is_hub() {
        query = query.bind(provider);
    }
    let administrators: Vec<(String, String, String, String)> =
        query.fetch_all(&mut *transaction).await?;
    let found: Vec<_> = administrators
        .iter()
        .filter(|(other, _, _, name)| other == key && organisation.is_none_or(|o| o == name))
        .collect();
    let (person_id, organisation_id) = match found.as_slice() {
        [(_, person_id, organisation_id, _)] => (person_id, organisation_id),
        [] => {
            let keys: Vec<&str> = administrators
                .iter()
                .map(|(key, ..)| key.as_str())
                .collect();
            let which = if product.is_hub() {
                " and without an account at the sign-in provider"
            } else {
                ""
            };
            bail!(
                "there is no person {key:?} with all permissions{which}. Use one of these: {}",
                keys.join(", ")
            );
        }
        several => {
            let names: Vec<&str> = several.iter().map(|(.., name)| name.as_str()).collect();
            bail!(
                "{key:?} is in several organisations. Add the name of one: {}",
                names.join(", ")
            );
        }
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
        organisation_id,
        "sign_in_link.made",
        key,
        json!({ "minutes": LINK_MINUTES }),
    )
    .await?;
    transaction.commit().await?;
    // After the # it never reaches the log of a server or a proxy.
    let page = if product.is_hub() {
        "invitation"
    } else {
        "sign-in-link"
    };
    Ok(format!("{address}/{page}#{secret}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hub_says_what_to_set_and_where_the_provider_comes_back() {
        let message = provider_missing("https://hub.acme.example");
        for part in [
            "GITHUB_CLIENT_ID",
            "GITHUB_CLIENT_SECRET",
            "https://hub.acme.example/github",
            "OIDC_ISSUER",
            "https://hub.acme.example/oidc",
        ] {
            assert!(message.contains(part), "{message}");
        }
    }
}
