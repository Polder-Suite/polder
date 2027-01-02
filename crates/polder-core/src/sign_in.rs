//! Browser sessions, and what guards the way to one.
//!
//! People sign in with Polder Hub, see [`crate::hub`]. Hub itself signs them in with an
//! outside account and makes the first one.

use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{
    access, audit,
    auth::{self, Actor, ActorKind, NewToken},
    config::{self, GitHubApp, OidcApp, Provider, SuiteSecret},
    error::ApiError,
    limiter::Limiter,
    server::Product,
    suite::{self, InstalledProduct},
    theme,
};

/// The page of a product that Polder Hub sends people back to.
pub const RETURN_PATH: &str = "/signed-in";
const SESSION_DAYS: i32 = 30;
const DAY: i64 = 24 * 60 * 60;

/// What sign-in keeps in memory while the server runs.
pub struct SignIn {
    pub product: &'static Product,
    /// For example `https://on-call.acme.example`.
    public_url: Option<String>,
    /// For the menu in the screens. In Hub those with an address are its products.
    products: Vec<InstalledProduct>,
    suite_secret: OnceLock<SuiteSecret>,
    setup_code: OnceLock<String>,
    open_sign_up: AtomicBool,
    beta_limits: AtomicBool,
    provider: OnceLock<Provider>,
    local_hub: OnceLock<Router>,
    pub limiter: Limiter,
    /// Held while Hub is asked for the workspaces. Says whether the last time worked.
    pub(crate) refreshing: Arc<tokio::sync::Mutex<bool>>,
}

impl SignIn {
    pub fn new(product: &'static Product, public_url: Option<String>) -> Arc<Self> {
        Self::with_products(product, public_url, Vec::new())
    }

    /// `products` are the products of this installation, see [`crate::suite`].
    pub fn with_products(
        product: &'static Product,
        public_url: Option<String>,
        products: Vec<InstalledProduct>,
    ) -> Arc<Self> {
        Arc::new(Self {
            product,
            public_url,
            products,
            suite_secret: OnceLock::new(),
            setup_code: OnceLock::new(),
            open_sign_up: AtomicBool::new(false),
            beta_limits: AtomicBool::new(false),
            provider: OnceLock::new(),
            local_hub: OnceLock::new(),
            limiter: Limiter::default(),
            refreshing: Arc::default(),
        })
    }

    /// Only for Hub: from now on anybody can make an organisation, see `OPEN_SIGN_UP`.
    pub fn allow_sign_up(&self) {
        self.open_sign_up.store(true, Ordering::Relaxed);
    }

    pub fn is_sign_up_allowed(&self) -> bool {
        self.open_sign_up.load(Ordering::Relaxed)
    }

    /// There is a limit to what an organisation can keep, see [`crate::limits`]. Set it
    /// before [`crate::server::background`].
    pub fn limit_use(&self) {
        self.beta_limits.store(true, Ordering::Relaxed);
    }

    pub(crate) fn is_use_limited(&self) -> bool {
        self.beta_limits.load(Ordering::Relaxed)
    }

    /// Only for Hub: where people sign up and in. Set it before the server answers.
    pub fn use_provider(&self, provider: Provider) {
        // Set once, so a second call changes nothing.
        let _ = self.provider.set(provider);
    }

    pub fn use_github(&self, app: GitHubApp) {
        self.use_provider(Provider::GitHub(app));
    }

    pub fn use_oidc(&self, app: OidcApp) {
        self.use_provider(Provider::Oidc(app));
    }

    pub fn provider(&self) -> Option<&Provider> {
        self.provider.get()
    }

    /// Only for a product that runs in one program with Hub: the router of Hub. Calls to
    /// Hub are handed to it and do not go over the network. It checks them like calls from
    /// outside. Set it before the server answers.
    pub fn use_local_hub(&self, hub: Router) {
        // Set once, so a second call changes nothing.
        let _ = self.local_hub.set(hub);
    }

    pub(crate) fn local_hub(&self) -> Option<&Router> {
        self.local_hub.get()
    }

    /// The path of the public address, such as `/on-call`, without a slash at the end.
    /// Empty when the product has the whole address.
    pub fn base_path(&self) -> &str {
        match &self.public_url {
            Some(url) => split_address(url).1,
            None => "",
        }
    }

    /// `SUITE_SECRET`. Set it before the server answers.
    pub fn use_suite_secret(&self, secret: SuiteSecret) {
        // Set once, so a second call changes nothing.
        let _ = self.suite_secret.set(secret);
    }

    pub fn suite_secret(&self) -> Result<&SuiteSecret, ApiError> {
        self.suite_secret
            .get()
            .ok_or_else(|| ApiError::internal("SUITE_SECRET is not set"))
    }

    /// The products of this installation, see [`crate::suite`].
    pub fn products(&self) -> &[InstalledProduct] {
        &self.products
    }

    /// Only for Hub. With sign-up open the first person signs up like everyone, and
    /// without it they need the setup code.
    pub async fn setup_needed(&self, pool: &PgPool) -> Result<bool, sqlx::Error> {
        if self.is_sign_up_allowed() {
            return Ok(false);
        }
        sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM local_accounts)")
            .fetch_one(pool)
            .await
    }

    /// Where people sign in, from `HUB_URL`.
    pub(crate) fn hub_url(&self) -> Option<&str> {
        suite::hub_url(&self.products)
    }

    /// Only for Hub. Makes the setup code when setup is needed. Call it when the tables are
    /// ready, until then setup answers that the server is starting.
    pub async fn prepare_setup(&self, pool: &PgPool) -> Result<Option<&str>, sqlx::Error> {
        if !self.setup_needed(pool).await? {
            return Ok(None);
        }
        let code = new_setup_code()?;
        Ok(Some(self.setup_code.get_or_init(|| code)))
    }

    /// Whether someone typed the setup code. Nothing when there is none yet.
    pub fn is_setup_code(&self, typed: &str) -> Option<bool> {
        let code = self.setup_code.get()?;
        // Comparing hashes takes the same time however much of the code is right.
        Some(auth::hash(&plain_code(typed)) == auth::hash(&plain_code(code)))
    }

    /// Where this product is for a browser, and for the other servers.
    pub fn address(&self, headers: &HeaderMap) -> Result<String, ApiError> {
        if let Some(url) = &self.public_url {
            return Ok(url.clone());
        }
        let host = headers.get(header::HOST);
        host.and_then(|host| host.to_str().ok())
            .and_then(|host| config::origin(&format!("http://{host}")))
            .ok_or_else(|| {
                ApiError::invalid(
                    "The request does not say at which address this product is",
                    "Set PUBLIC_URL to the address in the browser",
                )
            })
    }

    /// Counts a wrong secret. Returns the answer when there were too many. The right one
    /// always works, which is safe because secrets are far too long to guess.
    pub fn count_wrong(&self, what: &[u8]) -> Option<Response> {
        let tried = self.limiter.try_now(what, Instant::now());
        tried.err().map(too_many_tries)
    }

    fn is_https(&self) -> bool {
        self.public_url
            .as_deref()
            .is_some_and(|url| url.starts_with("https://"))
    }

    /// Browsers share cookies between ports, so every product has its own name.
    fn session_cookie(&self) -> String {
        // Browsers only accept this prefix from the site itself, over https.
        let prefix = if self.is_https() { "__Host-" } else { "" };
        format!("{prefix}{}", self.product.command)
    }

    /// The secret of the session in the cookie, which may have ended.
    pub(crate) fn session<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        cookie(headers, &self.session_cookie())
    }

    /// Ends the session of this browser, if it has one, because a new one takes its place.
    pub async fn end_session(
        &self,
        connection: &mut PgConnection,
        headers: &HeaderMap,
    ) -> Result<(), sqlx::Error> {
        let Some(secret) = self.session(headers) else {
            return Ok(());
        };
        sqlx::query(
            "UPDATE tokens SET revoked_at = now()
             WHERE hash = $1 AND is_session AND revoked_at IS NULL",
        )
        .bind(auth::hash(secret))
        .execute(connection)
        .await?;
        Ok(())
    }

    /// Belongs to what this browser is doing at Hub.
    fn flow_name(&self) -> String {
        format!("{}-flow", self.session_cookie())
    }

    pub(crate) fn flow<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        cookie(headers, &self.flow_name())
    }

    pub(crate) fn flow_cookie(&self, value: &str, minutes: i32) -> Result<HeaderValue, ApiError> {
        self.set_cookie(&self.flow_name(), value, i64::from(minutes) * 60)
    }

    /// A browser sends the cookie along with requests that other sites make, so
    /// a change must come from our own pages. Every browser sends one of these
    /// headers with a change, and a page cannot set them.
    pub fn check_same_origin(&self, headers: &HeaderMap) -> Result<(), ApiError> {
        let text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
        let is_same = match (text("sec-fetch-site"), text("origin")) {
            (Some(site), _) => site == "same-origin",
            (None, Some(origin)) => match &self.public_url {
                Some(url) => origin == split_address(url).0,
                None => origin
                    .split_once("://")
                    .is_some_and(|(_, host)| Some(host) == text("host")),
            },
            (None, None) => false,
        };
        if is_same {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "cross_site",
                "This request does not come from the product's own pages",
                "Open the product itself, or use a token in a script. Behind a proxy, \
                 set PUBLIC_URL to the address in the browser.",
            ))
        }
    }

    pub fn add_session_cookie(
        &self,
        response: &mut Response,
        secret: &str,
    ) -> Result<(), ApiError> {
        let seconds = i64::from(SESSION_DAYS) * DAY;
        let cookie = self.set_cookie(&self.session_cookie(), secret, seconds)?;
        response.headers_mut().append(header::SET_COOKIE, cookie);
        Ok(())
    }

    /// Tells the browser to forget its session.
    pub fn clear_session_cookie(&self, response: &mut Response) -> Result<(), ApiError> {
        let cookie = self.set_cookie(&self.session_cookie(), "", 0)?;
        response.headers_mut().append(header::SET_COOKIE, cookie);
        Ok(())
    }

    fn set_cookie(&self, name: &str, value: &str, seconds: i64) -> Result<HeaderValue, ApiError> {
        let secure = if self.is_https() { "; Secure" } else { "" };
        format!("{name}={value}; Path=/; Max-Age={seconds}; HttpOnly; SameSite=Strict{secure}")
            .try_into()
            .map_err(ApiError::internal)
    }
}

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/session", get(get_session).delete(log_out))
}

#[derive(sqlx::FromRow)]
pub struct Account {
    pub person_id: String,
    pub organisation_id: String,
    pub permissions: Option<Vec<String>>,
}

/// The caller holds a lock on the account.
pub async fn start_session(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    account: Account,
    key: &str,
) -> Result<(Actor, String), sqlx::Error> {
    let permissions = account.permissions.unwrap_or_else(|| {
        let all = sign_in.product.permissions.iter();
        all.map(|permission| (*permission).to_owned()).collect()
    });
    let new = NewToken {
        organisation_id: &account.organisation_id,
        name: "Browser session",
        kind: ActorKind::Person,
        person_key: Some(key),
        permissions: &permissions,
        workspace_id: None,
    };
    let (token_id, secret) = auth::create_session(connection, new, SESSION_DAYS).await?;
    let mut actor = Actor {
        organisation_id: account.organisation_id,
        token_id,
        kind: ActorKind::Person,
        person_key: Some(key.to_owned()),
        permissions,
        is_session: true,
        access: Default::default(),
        role: None,
    };
    access::load(connection, sign_in.product.is_hub(), &mut actor).await?;
    audit::record(connection, &actor, "session.started", key, json!({})).await?;
    Ok((actor, secret))
}

pub async fn signed_in(
    pool: &PgPool,
    sign_in: &SignIn,
    status: StatusCode,
    actor: &Actor,
    secret: &str,
) -> Result<Response, ApiError> {
    let body = session_body(pool, sign_in, actor).await?;
    let mut response = (status, Json(body)).into_response();
    sign_in.add_session_cookie(&mut response, secret)?;
    Ok(response)
}

pub async fn session_body(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &Actor,
) -> Result<Value, sqlx::Error> {
    let (organisation, name): (String, Option<String>) = sqlx::query_as(
        "SELECT o.name, p.name FROM organisations o
         LEFT JOIN people p ON p.organisation_id = o.id AND p.key = $2
         WHERE o.id = $1",
    )
    .bind(&actor.organisation_id)
    .bind(&actor.person_key)
    .fetch_one(pool)
    .await?;
    let theme = theme::find(pool, actor).await?;
    // The token of a service has no person.
    let person = name.map(|name| json!({ "key": actor.person_key, "name": name }));
    Ok(json!({
        "product": sign_in.product.name,
        "organisation": { "name": organisation },
        "person": person,
        "permissions": actor.permissions,
        "role": actor.role,
        "theme": theme,
        "products": sign_in.products,
    }))
}

async fn get_session(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(session_body(&pool, &sign_in, &actor).await?))
}

async fn log_out(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<impl IntoResponse, ApiError> {
    let mut transaction = pool.begin().await?;
    let ended = sqlx::query("UPDATE tokens SET revoked_at = now() WHERE id = $1 AND is_session")
        .bind(&actor.token_id)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
    if ended == 0 {
        return Err(ApiError::invalid(
            "This request uses a token, which is not a session",
            "Only a browser that signed in can sign out",
        ));
    }
    let person = actor.person()?;
    audit::record(&mut transaction, &actor, "session.ended", person, json!({})).await?;
    transaction.commit().await?;
    let cookie = sign_in.set_cookie(&sign_in.session_cookie(), "", 0)?;
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]))
}

/// Splits an address into the origin, which is what a browser sends as `Origin`, and the
/// path after it.
fn split_address(url: &str) -> (&str, &str) {
    let host = url.find("://").map_or(0, |found| found + 3);
    match url[host..].find('/') {
        Some(slash) => {
            let (origin, path) = url.split_at(host + slash);
            (origin, path.trim_end_matches('/'))
        }
        None => (url, ""),
    }
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(found, _)| *found == name)
        .map(|(_, value)| value)
}

/// 80 random bits, without letters that look like a digit.
fn new_setup_code() -> Result<String, sqlx::Error> {
    const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let random: [u8; 16] = auth::random()?;
    let letters = random.map(|byte| char::from(LETTERS[usize::from(byte % 32)]));
    let groups: Vec<String> = letters
        .chunks(4)
        .map(|group| group.iter().collect())
        .collect();
    Ok(groups.join("-"))
}

/// People may leave out the hyphens or type small letters.
fn plain_code(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|letter| letter.to_ascii_uppercase())
        .collect()
}

pub fn too_many_tries(wait: std::time::Duration) -> Response {
    let seconds = wait.as_secs() + 1;
    let error = ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_tries",
        "There were too many wrong tries",
        format!("Wait {} minutes and try again", seconds.div_ceil(60)),
    );
    ([(header::RETRY_AFTER, seconds.to_string())], error).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_an_origin_and_a_path() {
        for (url, origin, path) in [
            ("https://acme.example", "https://acme.example", ""),
            ("https://acme.example/", "https://acme.example", ""),
            (
                "https://acme.example/on-call",
                "https://acme.example",
                "/on-call",
            ),
            (
                "http://127.0.0.1:4100/docs/",
                "http://127.0.0.1:4100",
                "/docs",
            ),
        ] {
            assert_eq!(split_address(url), (origin, path), "{url}");
        }
    }
}
