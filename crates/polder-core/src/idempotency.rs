//! `Idempotency-Key`: the same key within 24 hours returns the first answer again.

use axum::{
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::{auth::Actor, error::ApiError};

const MAX_BODY: usize = 2 * 1024 * 1024;

#[derive(sqlx::FromRow)]
struct Stored {
    request_hash: Vec<u8>,
    status: Option<i16>,
    content_type: Option<String>,
    body: Option<Vec<u8>>,
    /// What the sender could read then. Empty means everything.
    seen: Option<Vec<String>>,
}

/// Middleware. Runs after [`crate::auth::authenticate`].
pub async fn replay(
    State(pool): State<PgPool>,
    actor: Actor,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let key = match request.headers().get("idempotency-key") {
        Some(key) if request.method() == Method::POST => key
            .to_str()
            .ok()
            .filter(|key| (1..=255).contains(&key.len()))
            .ok_or_else(|| {
                ApiError::invalid(
                    "The Idempotency-Key is not valid",
                    "Use 1 to 255 plain characters, for example a UUID",
                )
            })?
            .to_owned(),
        _ => return Ok(next.run(request).await),
    };

    let (parts, body) = request.into_parts();
    let body = to_bytes(body, MAX_BODY).await.map_err(|_| {
        ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "body_too_large",
            "The request could not be read or is larger than 2 MB",
            "Send a smaller request",
        )
    })?;
    let mut hash = Sha256::new();
    hash.update(parts.uri.to_string());
    hash.update([0]);
    hash.update(&body);
    let hash = hash.finalize().to_vec();

    sqlx::query(
        "DELETE FROM idempotency_keys
         WHERE token_id = $1 AND created_at < now() - interval '24 hours'",
    )
    .bind(&actor.token_id)
    .execute(&pool)
    .await?;
    // A request that never finished, for example because the server stopped,
    // may run again after a minute.
    let claimed = sqlx::query(
        "INSERT INTO idempotency_keys AS k (token_id, key, request_hash, seen)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (token_id, key) DO UPDATE
         SET request_hash = excluded.request_hash, seen = excluded.seen, created_at = now()
         WHERE k.status IS NULL AND k.created_at < now() - interval '1 minute'",
    )
    .bind(&actor.token_id)
    .bind(&key)
    .bind(&hash)
    .bind(actor.readable())
    .execute(&pool)
    .await?
    .rows_affected()
        == 1;

    if !claimed {
        let stored: Option<Stored> = sqlx::query_as(
            "SELECT request_hash, status, content_type, body, seen
             FROM idempotency_keys WHERE token_id = $1 AND key = $2",
        )
        .bind(&actor.token_id)
        .bind(&key)
        .fetch_optional(&pool)
        .await?;
        return answer_again(stored, &hash, &actor);
    }

    let response = next.run(Request::from_parts(parts, Body::from(body))).await;
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap_or_default();
    // A server error or a limit may be gone next time, so that answer is not kept.
    if parts.status.is_server_error() || parts.status == StatusCode::TOO_MANY_REQUESTS {
        sqlx::query("DELETE FROM idempotency_keys WHERE token_id = $1 AND key = $2")
            .bind(&actor.token_id)
            .bind(&key)
            .execute(&pool)
            .await?;
    } else {
        let content_type = parts
            .headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok());
        let saved = sqlx::query(
            "UPDATE idempotency_keys SET status = $3, content_type = $4, body = $5
             WHERE token_id = $1 AND key = $2",
        )
        .bind(&actor.token_id)
        .bind(&key)
        .bind(parts.status.as_u16() as i16)
        .bind(content_type)
        .bind(body.as_ref())
        .execute(&pool)
        .await;
        // The work is done, so the caller gets the real answer either way.
        if let Err(error) = saved {
            tracing::error!(%error, "Could not save the answer for an Idempotency-Key");
        }
    }
    Ok(Response::from_parts(parts, Body::from(body)))
}

fn answer_again(stored: Option<Stored>, hash: &[u8], actor: &Actor) -> Result<Response, ApiError> {
    if stored.as_ref().is_some_and(|s| s.request_hash != hash) {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "idempotency_key_reused",
            "This Idempotency-Key was used for a different request",
            "Use a new key for every new request",
        ));
    }
    let Some((status, stored)) = stored.and_then(|s| Some((s.status?, s))) else {
        let mut response = ApiError::conflict(
            "request_in_progress",
            "The first request with this Idempotency-Key is still running",
            "Wait a moment and send the same request again",
        )
        .into_response();
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("5"));
        return Ok(response);
    };
    if !still_sees(actor, stored.seen.as_deref()) {
        return Err(ApiError::conflict(
            "answer_not_available",
            "This was done already, and its answer may hold what you can no longer see",
            "Read what you made with a new request",
        ));
    }
    // The text goes when a person in it deletes their account, see `erasure`.
    let Some(body) = stored.body else {
        return Err(ApiError::conflict(
            "answer_not_available",
            "This was done already, and its answer is not kept anymore",
            "Read what you made with a new request",
        ));
    };
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = u16::try_from(status)
        .ok()
        .and_then(|status| StatusCode::from_u16(status).ok())
        .unwrap_or(StatusCode::OK);
    if let Some(value) = stored
        .content_type
        .and_then(|value| HeaderValue::from_str(&value).ok())
    {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    Ok(response)
}

/// Whether everything that could be read then can be read now.
fn still_sees(actor: &Actor, then: Option<&[String]>) -> bool {
    match (actor.readable(), then) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(now), Some(then)) => then.iter().all(|id| now.contains(id)),
    }
}
