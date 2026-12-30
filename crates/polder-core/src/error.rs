//! Error answers in the RFC 9457 format. They always say how to fix the problem.

use std::fmt::Display;

use axum::{
    Json,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub title: String,
    pub fix: String,
}

impl ApiError {
    pub fn new(
        status: StatusCode,
        code: &'static str,
        title: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            status,
            code,
            title: title.into(),
            fix: fix.into(),
        }
    }

    pub fn invalid(title: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", title, fix)
    }

    pub fn not_found(title: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", title, fix)
    }

    pub fn conflict(code: &'static str, title: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, code, title, fix)
    }

    pub fn forbidden(code: &'static str, title: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, code, title, fix)
    }

    /// The cause goes to the log, never to the caller.
    pub fn internal(cause: impl Display) -> Self {
        tracing::error!(%cause, "Internal error");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "Something went wrong on the server",
            "Try again. If it keeps failing, check the server log.",
        )
    }

    /// The server is starting, or Postgres is away for a moment.
    pub fn not_ready() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "not_ready",
            "The server is not ready yet",
            "Try again in a few seconds. If it keeps failing, check the server log.",
        )
    }

    pub fn body(&self) -> Value {
        json!({
            "type": format!(
                "https://polder.example/errors/{}",
                self.code.replace('_', "-")
            ),
            "status": self.status.as_u16(),
            "code": self.code,
            "title": self.title,
            "fix": self.fix,
        })
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            [(header::CONTENT_TYPE, "application/problem+json")],
            Json(self.body()),
        )
            .into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        // Postgres cannot store the null character in text or in JSON.
        let code = error.as_database_error().and_then(|error| error.code());
        if matches!(code.as_deref(), Some("22021" | "22P05")) {
            return Self::invalid(
                "The text contains a character that cannot be stored",
                "Remove null characters",
            );
        }
        // A missing table or column means that the tables are still being made.
        let is_starting = matches!(code.as_deref(), Some("42P01" | "42703" | "57P03"));
        if is_starting || matches!(error, sqlx::Error::PoolTimedOut | sqlx::Error::Io(_)) {
            tracing::warn!(%error, "The database is not ready");
            return Self::not_ready();
        }
        Self::internal(error)
    }
}

pub async fn unknown_path() -> ApiError {
    ApiError::not_found("This path does not exist", "Check the path and the version")
}

pub async fn unknown_method() -> ApiError {
    ApiError::new(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "This path does not support that method",
        "Check the method in the API documentation",
    )
}
