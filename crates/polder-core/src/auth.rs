//! Tokens, and the actor behind every request.

use axum::{
    extract::{FromRequestParts, Request, State},
    http::{StatusCode, header, request::Parts},
    middleware::Next,
    response::Response,
};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};

use crate::{error::ApiError, id};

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

/// Who sent the request. The token decides the workspace.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Actor {
    pub workspace_id: String,
    pub token_id: String,
    pub kind: ActorKind,
    /// The person, or the person an agent acts for. Empty for a service.
    pub person_key: Option<String>,
    pub permissions: Vec<String>,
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
pub async fn authenticate(
    State(pool): State<PgPool>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
        .ok_or_else(unauthorized)?;
    let actor: Actor = sqlx::query_as(
        "SELECT workspace_id, id AS token_id, kind, person_key, permissions
         FROM tokens WHERE hash = $1 AND revoked_at IS NULL",
    )
    .bind(hash(token))
    .fetch_optional(&pool)
    .await?
    .ok_or_else(unauthorized)?;
    request.extensions_mut().insert(actor);
    Ok(next.run(request).await)
}

fn unauthorized() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "The token is missing, unknown or revoked",
        "Send a valid token as Authorization: Bearer {token}",
    )
}

fn hash(token: &str) -> Vec<u8> {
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
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|error| sqlx::Error::Protocol(error.to_string()))?;
    let secret: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    let token = format!("polder_{secret}");
    sqlx::query(
        "INSERT INTO tokens (id, workspace_id, name, hash, kind, person_key, permissions)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id::new("tok"))
    .bind(new.workspace_id)
    .bind(new.name)
    .bind(hash(&token))
    .bind(new.kind.as_str())
    .bind(new.person_key)
    .bind(new.permissions)
    .execute(connection)
    .await?;
    Ok(token)
}
