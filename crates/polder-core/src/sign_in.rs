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
    error::ApiError,
    http::{Body, check_key, check_name},
    limiter::Limiter,
    password, people,
    server::Product,
    suite::InstalledProduct,
};

const SESSION_DAYS: i32 = 30;
const KNOWN_BROWSER_DAYS: i32 = 365;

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

    fn set_cookie(&self, name: &str, value: &str, days: i32) -> Result<HeaderValue, ApiError> {
        let secure = if self.is_https() { "; Secure" } else { "" };
        let seconds = i64::from(days) * 24 * 60 * 60;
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
        account: Option<&Account>,
    ) -> Result<Vec<u8>, sqlx::Error> {
        let secret = cookie(headers, &self.known_browser_cookie()).unwrap_or_default();
        let known: Option<String> = sqlx::query_scalar(
            "SELECT id FROM tokens
             WHERE hash = $1 AND is_session AND workspace_id = $2 AND person_key = $3",
        )
        .bind(auth::hash(secret))
        .bind(account.map(|account| &account.workspace_id))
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
    Ok(Json(json!({ "needed": setup_needed(&pool).await? })))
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

async fn set_up(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(new): Body<NewAccount>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    if !setup_needed(&pool).await? {
        return Err(already_set_up());
    }
    let code = sign_in.setup_code.get().ok_or_else(ApiError::not_ready)?;
    // Comparing hashes takes the same time however much of the code is right.
    if auth::hash(&plain_code(&new.code)) != auth::hash(&plain_code(code)) {
        // The right code always works, so nobody can block setup with wrong ones.
        // That is safe because the code is far too long to guess.
        return match sign_in.limiter.try_now(b"setup", Instant::now()) {
            Err(wait) => Ok(too_many_tries(wait)),
            Ok(()) => Err(ApiError::forbidden(
                "wrong_code",
                "The setup code is not right",
                "Copy the code from the log of the server. Every start makes a new one.",
            )),
        };
    }
    let workspace = check_name("workspace", &new.workspace)?;
    let name = check_name("name", &new.name)?;
    check_key("person", &new.key)?;
    password::check_length(&new.password)?;
    let password_hash = password::hash(new.password).await?;

    let mut transaction = pool.begin().await?;
    // Of two people who do this at once, the second waits here and is refused.
    sqlx::query("LOCK TABLE local_accounts IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *transaction)
        .await?;
    let done: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM local_accounts)")
        .fetch_one(&mut *transaction)
        .await?;
    if done {
        return Err(already_set_up());
    }
    // Both can exist already, because the `token` command makes them too.
    let workspace_id = people::ensure_workspace(&mut transaction, workspace).await?;
    people::ensure_person(&mut transaction, &workspace_id, &new.key).await?;
    let person_id: String = sqlx::query_scalar(
        "UPDATE people SET name = $3 WHERE workspace_id = $1 AND key = $2 RETURNING id",
    )
    .bind(&workspace_id)
    .bind(&new.key)
    .bind(name)
    .fetch_one(&mut *transaction)
    .await?;
    sqlx::query("INSERT INTO local_accounts (person_id, password_hash) VALUES ($1, $2)")
        .bind(&person_id)
        .bind(&password_hash)
        .execute(&mut *transaction)
        .await?;
    let account = Account {
        person_id,
        workspace_id,
        password_hash,
        permissions: None,
    };
    let (actor, secret) = start_session(&mut transaction, &sign_in, account, &new.key).await?;
    audit::record(
        &mut transaction,
        &actor,
        "setup.done",
        &new.key,
        json!({ "workspace": workspace, "name": name }),
    )
    .await?;
    transaction.commit().await?;
    signed_in(&pool, &sign_in, StatusCode::CREATED, &actor, &secret).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    /// The name. Only needed when this person exists in several workspaces.
    workspace: Option<String>,
    key: String,
    password: String,
}

#[derive(sqlx::FromRow)]
pub(crate) struct Account {
    pub person_id: String,
    pub workspace_id: String,
    pub password_hash: String,
    pub permissions: Option<Vec<String>>,
}

async fn log_in(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(login): Body<Login>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let workspace = login.workspace.as_deref().map(str::trim);
    let mut accounts: Vec<Account> = sqlx::query_as(
        "SELECT a.person_id, p.workspace_id, a.password_hash, a.permissions
         FROM local_accounts a
         JOIN people p ON p.id = a.person_id
         JOIN workspaces w ON w.id = p.workspace_id
         WHERE p.key = $1 AND ($2::text IS NULL OR w.name = $2) LIMIT 2",
    )
    .bind(&login.key)
    .bind(workspace.filter(|name| !name.is_empty()))
    .fetch_all(&pool)
    .await?;
    // With two accounts we cannot know which one is meant.
    let account = accounts.pop().filter(|_| accounts.is_empty());

    let guess_key = sign_in
        .guess_key(&pool, &headers, &login, account.as_ref())
        .await?;
    // Counted before the check, so that guesses at the same time count too.
    if let Err(wait) = sign_in.limiter.try_now(&guess_key, Instant::now()) {
        return Ok(too_many_tries(wait));
    }
    let hash = account.as_ref().map(|a| a.password_hash.clone());
    let is_right = password::matches(login.password, hash).await?;
    let Some(account) = account.filter(|_| is_right) else {
        return Err(wrong_login());
    };
    sign_in.limiter.give_back(&guess_key);

    let mut transaction = pool.begin().await?;
    // The password may have changed since it was checked. A change that comes
    // later waits for this, and then ends the new session too.
    let is_current = sqlx::query(
        "SELECT 1 FROM local_accounts WHERE person_id = $1 AND password_hash = $2 FOR SHARE",
    )
    .bind(&account.person_id)
    .bind(&account.password_hash)
    .fetch_optional(&mut *transaction)
    .await?
    .is_some();
    if !is_current {
        return Err(wrong_login());
    }
    let (actor, secret) = start_session(&mut transaction, &sign_in, account, &login.key).await?;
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
    for (name, days) in [
        (sign_in.session_cookie(), SESSION_DAYS),
        (sign_in.known_browser_cookie(), KNOWN_BROWSER_DAYS),
    ] {
        let cookie = sign_in.set_cookie(&name, secret, days)?;
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    Ok(response)
}

async fn session_body(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &Actor,
) -> Result<Value, sqlx::Error> {
    let (workspace, name): (String, Option<String>) = sqlx::query_as(
        "SELECT w.name, p.name FROM workspaces w
         LEFT JOIN people p ON p.workspace_id = w.id AND p.key = $2 WHERE w.id = $1",
    )
    .bind(&actor.workspace_id)
    .bind(&actor.person_key)
    .fetch_one(pool)
    .await?;
    // The token of a service has no person.
    let person = name.map(|name| json!({ "key": actor.person_key, "name": name }));
    Ok(json!({
        "product": sign_in.product.name,
        "workspace": { "name": workspace },
        "person": person,
        "permissions": actor.permissions,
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
