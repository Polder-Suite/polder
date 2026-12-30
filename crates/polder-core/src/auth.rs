//! Tokens and sessions, and the actor behind every request.

use std::sync::Arc;

use axum::{
    extract::{FromRequestParts, Request, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    middleware::Next,
    response::Response,
};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};

use crate::{error::ApiError, id, server::Product, sign_in::SignIn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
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

/// Who sent the request. The token or session decides the workspace.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Actor {
    pub workspace_id: String,
    pub token_id: String,
    pub kind: ActorKind,
    /// The person, or the person an agent acts for. Empty for a service.
    pub person_key: Option<String>,
    pub permissions: Vec<String>,
    /// A person in a browser, and not a token.
    pub is_session: bool,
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
    let actor = match bearer(headers) {
        Some(token) => find_actor(&pool, token).await?,
        None => {
            let secret = sign_in.session(headers).ok_or_else(unauthorized)?;
            if !request.method().is_safe() {
                sign_in.check_same_origin(headers)?;
            }
            find_session(&pool, sign_in.product, secret).await?
        }
    };
    request.extensions_mut().insert(actor);
    Ok(next.run(request).await)
}

/// Like [`authenticate`], but a session cookie does not count.
pub async fn authenticate_token(
    State(pool): State<PgPool>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer(request.headers()).ok_or_else(unauthorized)?;
    let actor = find_actor(&pool, token).await?;
    request.extensions_mut().insert(actor);
    Ok(next.run(request).await)
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(token.trim())
}

/// A session only works as a cookie and a token only as a header.
async fn find_actor(pool: &PgPool, secret: &str) -> Result<Actor, ApiError> {
    sqlx::query_as(
        "SELECT workspace_id, id AS token_id, kind, person_key, permissions, is_session
         FROM tokens
         WHERE hash = $1 AND NOT is_session AND revoked_at IS NULL
           AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(hash(secret))
    .fetch_optional(pool)
    .await?
    .ok_or_else(unauthorized)
}

/// A session has the permissions that the account has now, and not a copy from
/// when it started. Without an account it does not work.
async fn find_session(pool: &PgPool, product: &Product, secret: &str) -> Result<Actor, ApiError> {
    sqlx::query_as(
        "SELECT t.workspace_id, t.id AS token_id, t.kind, t.person_key,
            coalesce(a.permissions, $2) AS permissions, t.is_session
         FROM tokens t
         JOIN people p ON p.workspace_id = t.workspace_id AND p.key = t.person_key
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

pub(crate) fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub struct NewToken<'a> {
    pub workspace_id: &'a str,
    pub name: &'a str,
    pub kind: ActorKind,
    pub person_key: Option<&'a str>,
    pub permissions: &'a [String],
}

/// Stores a new token and returns it. It cannot be read again later.
pub async fn create_token(
    connection: &mut PgConnection,
    new: NewToken<'_>,
) -> Result<String, sqlx::Error> {
    let (_, token) = insert(connection, new, None).await?;
    Ok(token)
}

/// Returns the id and the secret for the cookie.
pub(crate) async fn create_session(
    connection: &mut PgConnection,
    new: NewToken<'_>,
    days: i32,
) -> Result<(String, String), sqlx::Error> {
    insert(connection, new, Some(days)).await
}

async fn insert(
    connection: &mut PgConnection,
    new: NewToken<'_>,
    session_days: Option<i32>,
) -> Result<(String, String), sqlx::Error> {
    let token = new_secret()?;
    let id = id::new("tok");
    sqlx::query(
        "INSERT INTO tokens (id, workspace_id, name, hash, kind, person_key, permissions,
            is_session, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8 IS NOT NULL, now() + make_interval(days => $8))",
    )
    .bind(&id)
    .bind(new.workspace_id)
    .bind(new.name)
    .bind(hash(&token))
    .bind(new.kind.as_str())
    .bind(new.person_key)
    .bind(new.permissions)
    .bind(session_days)
    .execute(connection)
    .await?;
    Ok((id, token))
}

/// Far too long to guess, so a fast hash is enough to store it.
pub(crate) fn new_secret() -> Result<String, sqlx::Error> {
    let secret: [u8; 32] = random()?;
    let secret: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("polder_{secret}"))
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N], sqlx::Error> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    Ok(bytes)
}
