//! First-time setup, signing in with a password, and browser sessions.

use std::{
    sync::{Arc, OnceLock},
    time::Instant,
};

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{
    audit,
    auth::{self, Actor, ActorKind, NewToken},
    config,
    error::ApiError,
    http::{Body, check_key, check_name},
    hub::Connection,
    limiter::Limiter,
    password, people,
    server::Product,
    suite::InstalledProduct,
};

/// The page of a product that Polder Hub sends people back to.
pub const RETURN_PATH: &str = "/signed-in";
const SESSION_DAYS: i32 = 30;
const KNOWN_BROWSER_DAYS: i32 = 365;
const DAY: i64 = 24 * 60 * 60;

/// What sign-in keeps in memory while the server runs.
pub struct SignIn {
    pub product: &'static Product,
    /// For example `https://on-call.acme.example`.
    public_url: Option<String>,
    /// For the menu in the screens.
    products: Vec<InstalledProduct>,
    setup_code: OnceLock<String>,
    pub(crate) limiter: Limiter,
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
            setup_code: OnceLock::new(),
            limiter: Limiter::default(),
        })
    }

    /// Makes the setup code when nobody can sign in yet. Call it when the
    /// tables are ready, until then setup answers that the server is starting.
    pub async fn prepare_setup(&self, pool: &PgPool) -> Result<Option<&str>, sqlx::Error> {
        if !setup_needed(pool).await? {
            return Ok(None);
        }
        let code = new_setup_code()?;
        Ok(Some(self.setup_code.get_or_init(|| code)))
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

    /// Holds the last session, also after it ended. See [`SignIn::guess_key`].
    fn known_browser_cookie(&self) -> String {
        format!("{}-known", self.session_cookie())
    }

    /// The secret of the session in the cookie, which may have ended.
    pub(crate) fn session<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        cookie(headers, &self.session_cookie())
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
    pub(crate) fn check_same_origin(&self, headers: &HeaderMap) -> Result<(), ApiError> {
        let text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
        let is_same = match (text("sec-fetch-site"), text("origin")) {
            (Some(site), _) => site == "same-origin",
            (None, Some(origin)) => match &self.public_url {
                Some(url) => origin == url,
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

    pub(crate) fn add_session_cookies(
        &self,
        response: &mut Response,
        secret: &str,
    ) -> Result<(), ApiError> {
        for (name, days) in [
            (self.session_cookie(), SESSION_DAYS),
            (self.known_browser_cookie(), KNOWN_BROWSER_DAYS),
        ] {
            let cookie = self.set_cookie(&name, secret, i64::from(days) * DAY)?;
            response.headers_mut().append(header::SET_COOKIE, cookie);
        }
        Ok(())
    }

    fn set_cookie(&self, name: &str, value: &str, seconds: i64) -> Result<HeaderValue, ApiError> {
        let secure = if self.is_https() { "; Secure" } else { "" };
        format!("{name}={value}; Path=/; Max-Age={seconds}; HttpOnly; SameSite=Strict{secure}")
            .try_into()
            .map_err(ApiError::internal)
    }

    /// What the wrong passwords are counted for. That is the person, but someone
    /// else can use up those tries. So a browser where this person signed in
    /// before has its own count, which nobody else can use up.
    async fn guess_key(
        &self,
        pool: &PgPool,
        headers: &HeaderMap,
        login: &Login,
        found: Option<&Checked>,
    ) -> Result<Vec<u8>, sqlx::Error> {
        let secret = cookie(headers, &self.known_browser_cookie()).unwrap_or_default();
        let known: Option<String> = sqlx::query_scalar(
            "SELECT id FROM tokens
             WHERE hash = $1 AND is_session AND workspace_id = $2 AND person_key = $3",
        )
        .bind(auth::hash(secret))
        .bind(found.map(|found| &found.account.workspace_id))
        .bind(&login.key)
        .fetch_optional(pool)
        .await?;
        Ok(match known {
            Some(session) => browser_guess_key(&session),
            None => auth::hash(&format!("person {}", login.key)),
        })
    }
}

/// See [`SignIn::guess_key`].
pub(crate) fn browser_guess_key(session_id: &str) -> Vec<u8> {
    auth::hash(&format!("browser {session_id}"))
}

/// Setup and login need no token.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/setup", get(get_setup).post(set_up))
        .route("/session", post(log_in))
}

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/session", get(get_session).delete(log_out))
}

async fn setup_needed(pool: &PgPool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM local_accounts)")
        .fetch_one(pool)
        .await
}

async fn get_setup(State(pool): State<PgPool>) -> Result<Json<Value>, ApiError> {
    let hub = Connection::find(&pool).await?;
    Ok(Json(json!({
        "needed": setup_needed(&pool).await?,
        "sign_in_with": hub.as_ref().map(Connection::shown),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewAccount {
    code: String,
    workspace: String,
    key: String,
    name: String,
    password: String,
}

/// Refuses when this is not the first account. The answer inside is the one for a wrong
/// code.
pub(crate) async fn check_setup(
    pool: &PgPool,
    sign_in: &SignIn,
    typed: &str,
) -> Result<Option<Response>, ApiError> {
    if !setup_needed(pool).await? {
        return Err(already_set_up());
    }
    let code = sign_in.setup_code.get().ok_or_else(ApiError::not_ready)?;
    // Comparing hashes takes the same time however much of the code is right.
    if auth::hash(&plain_code(typed)) == auth::hash(&plain_code(code)) {
        return Ok(None);
    }
    match sign_in.count_wrong(b"setup") {
        Some(refusal) => Ok(Some(refusal)),
        None => Err(ApiError::forbidden(
            "wrong_code",
            "The setup code is not right",
            "Copy the code from the log of the server. Every start makes a new one.",
        )),
    }
}

async fn set_up(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(new): Body<NewAccount>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    if let Some(refusal) = check_setup(&pool, &sign_in, &new.code).await? {
        return Ok(refusal);
    }
    password::check_length(&new.password)?;
    let mut first = FirstAccount {
        workspace: &new.workspace,
        key: &new.key,
        name: &new.name,
        password_hash: "",
    };
    first.check()?;
    let password_hash = password::hash(new.password).await?;
    first.password_hash = &password_hash;
    let mut transaction = pool.begin().await?;
    let (_, actor, secret) = first.save(&mut transaction, &sign_in).await?;
    transaction.commit().await?;
    signed_in(&pool, &sign_in, StatusCode::CREATED, &actor, &secret).await
}

pub(crate) struct FirstAccount<'a> {
    pub workspace: &'a str,
    pub key: &'a str,
    pub name: &'a str,
    pub password_hash: &'a str,
}

impl FirstAccount<'_> {
    fn check(&self) -> Result<(), ApiError> {
        check_name("workspace", self.workspace)?;
        check_name("name", self.name)?;
        check_key("person", self.key)
    }

    /// Gives this person all permissions and a session. Returns the id of the person too.
    pub(crate) async fn save(
        &self,
        connection: &mut PgConnection,
        sign_in: &SignIn,
    ) -> Result<(String, Actor, String), ApiError> {
        self.check()?;
        let (workspace, name) = (self.workspace.trim(), self.name.trim());
        // Of two people who do this at once, the second waits here and is refused.
        sqlx::query("LOCK TABLE local_accounts IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *connection)
            .await?;
        let done: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM local_accounts)")
            .fetch_one(&mut *connection)
            .await?;
        if done {
            return Err(already_set_up());
        }
        // Both can exist already, because the `token` command makes them too.
        let workspace_id = people::ensure_workspace(connection, workspace).await?;
        people::ensure_person(connection, &workspace_id, self.key).await?;
        let person_id: String = sqlx::query_scalar(
            "UPDATE people SET name = $3 WHERE workspace_id = $1 AND key = $2 RETURNING id",
        )
        .bind(&workspace_id)
        .bind(self.key)
        .bind(name)
        .fetch_one(&mut *connection)
        .await?;
        sqlx::query("INSERT INTO local_accounts (person_id, password_hash) VALUES ($1, $2)")
            .bind(&person_id)
            .bind(self.password_hash)
            .execute(&mut *connection)
            .await?;
        let account = Account {
            person_id: person_id.clone(),
            workspace_id,
            permissions: None,
        };
        let (actor, secret) = start_session(connection, sign_in, account, self.key).await?;
        let details = json!({ "workspace": workspace, "name": name });
        audit::record(connection, &actor, "setup.done", self.key, details).await?;
        Ok((person_id, actor, secret))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Login {
    /// The name. Only needed when this person exists in several workspaces.
    workspace: Option<String>,
    key: String,
    password: String,
}

impl Login {
    pub(crate) fn new(key: &str, password: String) -> Self {
        Self {
            workspace: None,
            key: key.to_owned(),
            password,
        }
    }
}

#[derive(sqlx::FromRow)]
pub(crate) struct Account {
    pub person_id: String,
    pub workspace_id: String,
    pub permissions: Option<Vec<String>>,
}

/// An account of which someone knows the password.
#[derive(sqlx::FromRow)]
pub(crate) struct Checked {
    #[sqlx(flatten)]
    pub account: Account,
    pub key: String,
    pub password_hash: String,
}

/// The inner error is the answer after too many tries.
pub(crate) async fn check_password(
    pool: &PgPool,
    sign_in: &SignIn,
    headers: &HeaderMap,
    login: Login,
) -> Result<Result<Checked, Response>, ApiError> {
    let workspace = login.workspace.as_deref().map(str::trim);
    let mut found: Vec<Checked> = sqlx::query_as(
        "SELECT a.person_id, p.workspace_id, a.permissions, p.key, a.password_hash
         FROM local_accounts a
         JOIN people p ON p.id = a.person_id
         JOIN workspaces w ON w.id = p.workspace_id
         WHERE p.key = $1 AND ($2::text IS NULL OR w.name = $2)
           AND a.password_hash IS NOT NULL LIMIT 2",
    )
    .bind(&login.key)
    .bind(workspace.filter(|name| !name.is_empty()))
    .fetch_all(pool)
    .await?;
    // With two accounts we cannot know which one is meant.
    let found = found.pop().filter(|_| found.is_empty());

    let guess_key = sign_in
        .guess_key(pool, headers, &login, found.as_ref())
        .await?;
    // Counted before the check, so that guesses at the same time count too.
    if let Err(wait) = sign_in.limiter.try_now(&guess_key, Instant::now()) {
        return Ok(Err(too_many_tries(wait)));
    }
    let hash = found.as_ref().map(|found| found.password_hash.clone());
    let is_right = password::matches(login.password, hash).await?;
    let found = found.filter(|_| is_right).ok_or_else(wrong_login)?;
    sign_in.limiter.give_back(&guess_key);
    Ok(Ok(found))
}

async fn log_in(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(login): Body<Login>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let found = match check_password(&pool, &sign_in, &headers, login).await? {
        Ok(found) => found,
        Err(refusal) => return Ok(refusal),
    };
    // Only said after the right password, so that it tells a stranger nothing.
    let hub = Connection::find(&pool).await?;
    if hub.is_some_and(|hub| hub.is_confirmed) && found.account.permissions.is_some() {
        return Err(ApiError::forbidden(
            "use_hub",
            "You sign in with Polder Hub here",
            "Only people with all permissions can still use a password",
        ));
    }

    let mut transaction = pool.begin().await?;
    // The password may have changed since it was checked. A change that comes
    // later waits for this, and then ends the new session too.
    let is_current = sqlx::query(
        "SELECT 1 FROM local_accounts WHERE person_id = $1 AND password_hash = $2 FOR SHARE",
    )
    .bind(&found.account.person_id)
    .bind(&found.password_hash)
    .fetch_optional(&mut *transaction)
    .await?
    .is_some();
    if !is_current {
        return Err(wrong_login());
    }
    let (actor, secret) =
        start_session(&mut transaction, &sign_in, found.account, &found.key).await?;
    transaction.commit().await?;
    signed_in(&pool, &sign_in, StatusCode::OK, &actor, &secret).await
}

/// The caller holds a lock on the account.
pub(crate) async fn start_session(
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
        workspace_id: &account.workspace_id,
        name: "Browser session",
        kind: ActorKind::Person,
        person_key: Some(key),
        permissions: &permissions,
    };
    let (token_id, secret) = auth::create_session(connection, new, SESSION_DAYS).await?;
    let actor = Actor {
        workspace_id: account.workspace_id,
        token_id,
        kind: ActorKind::Person,
        person_key: Some(key.to_owned()),
        permissions,
        is_session: true,
    };
    audit::record(connection, &actor, "session.started", key, json!({})).await?;
    Ok((actor, secret))
}

pub(crate) async fn signed_in(
    pool: &PgPool,
    sign_in: &SignIn,
    status: StatusCode,
    actor: &Actor,
    secret: &str,
) -> Result<Response, ApiError> {
    let body = session_body(pool, sign_in, actor).await?;
    let mut response = (status, Json(body)).into_response();
    sign_in.add_session_cookies(&mut response, secret)?;
    Ok(response)
}

#[derive(sqlx::FromRow)]
struct Shown {
    workspace: String,
    name: Option<String>,
    has_password: bool,
    has_all: bool,
    is_linked: bool,
}

pub(crate) async fn session_body(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &Actor,
) -> Result<Value, sqlx::Error> {
    let hub = Connection::find(pool).await?;
    let shown: Shown = sqlx::query_as(
        "SELECT w.name AS workspace, p.name, a.password_hash IS NOT NULL AS has_password,
            a.person_id IS NOT NULL AND a.permissions IS NULL AS has_all,
            l.person_id IS NOT NULL AS is_linked
         FROM workspaces w
         LEFT JOIN people p ON p.workspace_id = w.id AND p.key = $2
         LEFT JOIN local_accounts a ON a.person_id = p.id
         LEFT JOIN linked_people l ON l.person_id = p.id AND l.issuer = $3
            AND l.removed_at IS NULL
         WHERE w.id = $1",
    )
    .bind(&actor.workspace_id)
    .bind(&actor.person_key)
    .bind(hub.as_ref().map(|hub| &hub.address))
    .fetch_one(pool)
    .await?;
    let password = match &hub {
        Some(hub) if hub.is_confirmed && !shown.has_all => "not_used",
        _ if shown.has_password => "set",
        _ => "none",
    };
    // The token of a service has no person.
    let person = shown
        .name
        .map(|name| json!({ "key": actor.person_key, "name": name }));
    Ok(json!({
        "product": sign_in.product.name,
        "workspace": { "name": shown.workspace },
        "person": person,
        "permissions": actor.permissions,
        "products": sign_in.products,
        "sign_in": {
            "with": hub.as_ref().map(Connection::shown),
            "linked": shown.is_linked,
            // `not_used` for someone who only signs in with Hub.
            "password": password,
        },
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

fn wrong_login() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "wrong_login",
        "The name or the password is not right",
        "Check both. When there are several workspaces, also send the workspace.",
    )
}

fn already_set_up() -> ApiError {
    ApiError::conflict(
        "already_set_up",
        "The first account already exists",
        "Sign in with that account",
    )
}

pub(crate) fn too_many_tries(wait: std::time::Duration) -> Response {
    let seconds = wait.as_secs() + 1;
    let error = ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_tries",
        "There were too many wrong tries",
        format!("Wait {} minutes and try again", seconds.div_ceil(60)),
    );
    ([(header::RETRY_AFTER, seconds.to_string())], error).into_response()
}
