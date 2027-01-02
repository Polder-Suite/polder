//! Tokens and sessions, and the actor behind every request.

use std::sync::Arc;

use axum::{
    extract::{FromRequestParts, Request, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    middleware::Next,
    response::Response,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};

use crate::{
    access::{self, Access, Role},
    error::ApiError,
    id,
    server::Product,
    sign_in::SignIn,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum ActorKind {
    Person,
    Agent,
    Service,
}

impl ActorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Agent => "agent",
            Self::Service => "service",
        }
    }
}

/// Who sent the request. The token or session decides the organisation.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Actor {
    pub organisation_id: String,
    pub token_id: String,
    pub kind: ActorKind,
    /// The person, or the person an agent acts for. Empty for a service.
    pub person_key: Option<String>,
    pub permissions: Vec<String>,
    /// A person in a browser, and not a token.
    pub is_session: bool,
    /// Which workspaces they may read and change. See [`crate::access`].
    #[sqlx(skip)]
    pub access: Access,
    /// Empty for a service, and for someone without a role from Hub.
    #[sqlx(skip)]
    pub role: Option<Role>,
}

impl Actor {
    pub fn require(&self, permission: &str) -> Result<(), ApiError> {
        if self.permissions.iter().any(|granted| granted == permission) {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "missing_permission",
                format!("This token does not have the permission {permission}"),
                format!("Use a token with the permission {permission}"),
            ))
        }
    }

    /// The person who takes responsibility for an action.
    pub fn person(&self) -> Result<&str, ApiError> {
        self.person_key.as_deref().ok_or_else(|| {
            ApiError::forbidden(
                "person_required",
                "Only a person, or an agent acting for one, can do this",
                "Use a token that belongs to a person",
            )
        })
    }

    /// For what a token must never do, however much it may otherwise.
    pub fn require_session(&self, title: &str) -> Result<(), ApiError> {
        if self.is_session {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "session_required",
                title,
                "Sign in with a browser. A token cannot do this.",
            ))
        }
    }

    /// For actions that need an approval. Refused until approvals exist.
    pub fn refuse_agent(&self) -> Result<(), ApiError> {
        if self.kind == ActorKind::Agent {
            return Err(ApiError::forbidden(
                "agent_not_allowed",
                "An agent cannot do this by itself",
                "Ask the person you act for to do it",
            ));
        }
        Ok(())
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Actor {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        parts
            .extensions
            .get::<Self>()
            .cloned()
            .ok_or_else(unauthorized)
    }
}

/// Middleware that finds the [`Actor`] and refuses requests without one.
/// Accepts a token, or else the session cookie.
pub async fn authenticate(
    State((pool, sign_in)): State<(PgPool, Arc<SignIn>)>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let headers = request.headers();
    let mut actor = match bearer(headers) {
        Some(token) => find_actor(&pool, token).await?,
        None => {
            let secret = sign_in.session(headers).ok_or_else(unauthorized)?;
            if !request.method().is_safe() {
                sign_in.check_same_origin(headers)?;
            }
            find_session(&pool, sign_in.product, secret).await?
        }
    };
    let is_hub = sign_in.product.is_hub();
    access::load(&mut *pool.acquire().await?, is_hub, &mut actor).await?;
    request.extensions_mut().insert(actor);
    Ok(next.run(request).await)
}

/// Like [`authenticate`], but a session cookie does not count.
pub async fn authenticate_token(
    State((pool, sign_in)): State<(PgPool, Arc<SignIn>)>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer(request.headers()).ok_or_else(unauthorized)?;
    let mut actor = find_actor(&pool, token).await?;
    let is_hub = sign_in.product.is_hub();
    access::load(&mut *pool.acquire().await?, is_hub, &mut actor).await?;
    request.extensions_mut().insert(actor);
    Ok(next.run(request).await)
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(token.trim())
}

#[derive(sqlx::FromRow)]
struct FoundToken {
    #[sqlx(flatten)]
    actor: Actor,
    is_use_noted: bool,
}

/// A session only works as a cookie and a token only as a header. The view
/// `api_tokens` keeps a token within the account of its person.
async fn find_actor(pool: &PgPool, secret: &str) -> Result<Actor, ApiError> {
    let found: Option<FoundToken> = sqlx::query_as(
        "SELECT organisation_id, id AS token_id, kind, person_key, permissions,
            false AS is_session,
            coalesce(last_used_at > now() - interval '1 hour', false) AS is_use_noted
         FROM api_tokens
         WHERE hash = $1 AND works_here AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(hash(secret))
    .fetch_optional(pool)
    .await?;
    let found = found.ok_or_else(unauthorized)?;
    if !found.is_use_noted {
        // On its own, so that the request does not wait for it or fail with it.
        tokio::spawn(note_use(pool.clone(), found.actor.token_id.clone()));
    }
    Ok(found.actor)
}

async fn note_use(pool: PgPool, token_id: String) {
    // Of many requests at once one writes, and the others do not wait for it.
    let result = sqlx::query(
        "UPDATE tokens SET last_used_at = now() WHERE id =
            (SELECT id FROM tokens WHERE id = $1
               AND (last_used_at IS NULL OR last_used_at <= now() - interval '1 hour')
             FOR NO KEY UPDATE SKIP LOCKED)",
    )
    .bind(token_id)
    .execute(&pool)
    .await;
    if let Err(error) = result {
        // The next request tries again.
        tracing::debug!(%error, "Could not save when a token was used");
    }
}

/// A session has the permissions that the account has now, and not a copy from
/// when it started. Without an account it does not work.
pub(crate) async fn find_session(
    pool: &PgPool,
    product: &Product,
    secret: &str,
) -> Result<Actor, ApiError> {
    sqlx::query_as(
        "SELECT t.organisation_id, t.id AS token_id, t.kind, t.person_key,
            coalesce(a.permissions, $2) AS permissions, t.is_session
         FROM tokens t
         JOIN people p ON p.organisation_id = t.organisation_id AND p.key = t.person_key
         JOIN local_accounts a ON a.person_id = p.id
         WHERE t.hash = $1 AND t.is_session AND t.revoked_at IS NULL AND t.expires_at > now()",
    )
    .bind(hash(secret))
    .bind(product.permissions)
    .fetch_optional(pool)
    .await?
    .ok_or_else(unauthorized)
}

fn unauthorized() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "The token or session is missing, unknown or has ended",
        "Sign in, or send a valid token as Authorization: Bearer {token}",
    )
}

pub fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub struct NewToken<'a> {
    pub organisation_id: &'a str,
    pub name: &'a str,
    pub kind: ActorKind,
    pub person_key: Option<&'a str>,
    pub permissions: &'a [String],
    /// The id of the one workspace of a token of a service. Empty for everything else.
    pub workspace_id: Option<&'a str>,
}

/// Stores a new token and returns it. It cannot be read again later.
pub async fn create_token(
    connection: &mut PgConnection,
    new: NewToken<'_>,
) -> Result<String, sqlx::Error> {
    let (_, token) = insert(connection, new, false, None, None).await?;
    Ok(token)
}

/// For a person who is signed in. Returns the id and the token. Without `days` it
/// never expires.
pub async fn create_api_token(
    connection: &mut PgConnection,
    new: NewToken<'_>,
    days: Option<i32>,
    made_by: &str,
) -> Result<(String, String), sqlx::Error> {
    insert(connection, new, false, days, Some(made_by)).await
}

/// A new secret for a token, which keeps its id. The old one stops working. Without `days`
/// it never expires.
pub async fn replace_secret(
    connection: &mut PgConnection,
    id: &str,
    days: Option<i32>,
) -> Result<String, sqlx::Error> {
    let token = new_secret()?;
    sqlx::query(
        "UPDATE tokens SET hash = $2, expires_at = now() + make_interval(days => $3)
         WHERE id = $1 AND NOT is_session AND revoked_at IS NULL",
    )
    .bind(id)
    .bind(hash(&token))
    .bind(days)
    .execute(connection)
    .await?;
    Ok(token)
}

/// Returns the id and the secret for the cookie.
pub(crate) async fn create_session(
    connection: &mut PgConnection,
    new: NewToken<'_>,
    days: i32,
) -> Result<(String, String), sqlx::Error> {
    insert(connection, new, true, Some(days), None).await
}

async fn insert(
    connection: &mut PgConnection,
    new: NewToken<'_>,
    is_session: bool,
    days: Option<i32>,
    made_by: Option<&str>,
) -> Result<(String, String), sqlx::Error> {
    let token = new_secret()?;
    let id = id::new("tok");
    sqlx::query(
        "INSERT INTO tokens (id, organisation_id, name, hash, kind, person_key, permissions,
            is_session, expires_at, made_by, workspace_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, now() + make_interval(days => $9), $10, $11)",
    )
    .bind(&id)
    .bind(new.organisation_id)
    .bind(new.name)
    .bind(hash(&token))
    .bind(new.kind.as_str())
    .bind(new.person_key)
    .bind(new.permissions)
    .bind(is_session)
    .bind(days)
    .bind(made_by)
    .bind(new.workspace_id)
    .execute(connection)
    .await?;
    Ok((id, token))
}

/// Far too long to guess, so a fast hash is enough to store it.
pub fn new_secret() -> Result<String, sqlx::Error> {
    let secret: [u8; 32] = random()?;
    let secret: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("polder_{secret}"))
}

/// Whether this has the form of [`new_secret`].
pub(crate) fn is_secret(text: &str) -> bool {
    text.strip_prefix("polder_")
        .is_some_and(|rest| rest.len() == 64 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn random<const N: usize>() -> Result<[u8; N], sqlx::Error> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    Ok(bytes)
}
