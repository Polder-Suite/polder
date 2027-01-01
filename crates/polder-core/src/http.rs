//! Request parts that answer with an [`ApiError`] when they are not valid.

use axum::{
    extract::{FromRequest, FromRequestParts, Request},
    http::{HeaderMap, StatusCode, header, request::Parts},
};
use serde::de::DeserializeOwned;

use crate::{
    domain::{Key, Name},
    error::ApiError,
};

pub struct Body<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Body<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        match axum::Json::<T>::from_request(request, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(error) => Err(ApiError::new(
                error.status(),
                "invalid_body",
                error.body_text(),
                "Send valid JSON with the header Content-Type: application/json",
            )),
        }
    }
}

pub struct Query<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequestParts<S> for Query<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        match axum::extract::Query::<T>::from_request_parts(parts, state).await {
            Ok(axum::extract::Query(value)) => Ok(Self(value)),
            Err(error) => Err(ApiError::invalid(
                error.body_text(),
                "Check the names and values after the question mark",
            )),
        }
    }
}

/// [`Key::parse`] for code that still works with text.
pub fn check_key(what: &str, key: &str) -> Result<(), ApiError> {
    Key::parse(what, key)?;
    Ok(())
}

/// [`Name::parse`] for code that still works with text.
pub fn check_name(what: &str, name: &str) -> Result<String, ApiError> {
    Ok(Name::parse(what, name)?.into_string())
}

pub fn etag(version: i32) -> [(header::HeaderName, String); 1] {
    [(header::ETAG, format!("\"{version}\""))]
}

/// Checks an optional `If-Match` header. `current` is `None` for something new.
pub fn check_version(headers: &HeaderMap, current: Option<i32>) -> Result<(), ApiError> {
    let Some(expected) = headers.get(header::IF_MATCH) else {
        return Ok(());
    };
    let matches = current.is_some_and(|version| {
        expected == "*" || expected.as_bytes() == format!("\"{version}\"").as_bytes()
    });
    if matches {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::PRECONDITION_FAILED,
            "changed_by_someone_else",
            "This was changed after you read it",
            "Read it again, apply your change and send the new ETag in If-Match",
        ))
    }
}
