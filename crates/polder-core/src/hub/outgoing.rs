//! Calls to Hub.
//!
//! A call only goes to the address in `HUB_URL`, follows no redirects and stops after a few
//! seconds. Every failure gets the same message, so that it tells nothing about what is there.

use std::{pin::Pin, sync::OnceLock, time::Duration};

use axum::http::{HeaderValue, Method, Request, Response, StatusCode, header};
use openidconnect::{AsyncHttpClient, url::Url};
use serde::{Serialize, de::DeserializeOwned};

use super::NAME;
use crate::error::ApiError;

/// Enough for a list of tens of thousands of people.
const MOST_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub(super) enum Failure {
    #[error("it does not answer")]
    Unreachable(#[source] reqwest::Error),
    #[error("it refused this product")]
    Refused,
    #[error("another Hub is at this address than the one this product is connected to")]
    AnotherHub,
    #[error("{0}")]
    Unexpected(String),
}

impl Failure {
    pub(super) fn unexpected(cause: impl std::fmt::Display) -> Self {
        Self::Unexpected(cause.to_string())
    }

    /// The same for every cause, so that it tells nothing about what is there. The
    /// cause goes to the log.
    pub(super) fn into_error(self) -> ApiError {
        tracing::warn!(cause = ?self, "Could not use Polder Hub");
        if matches!(self, Self::AnotherHub) {
            return ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "another_hub",
                "This is another Polder Hub than the one this product is connected to",
                "Ask whoever runs the server. They can check HUB_URL, or get in with the \
                 command sign-in and connect this product again.",
            );
        }
        if matches!(self, Self::Refused) {
            return ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "hub_refused",
                format!("{NAME} does not know this product anymore"),
                "Ask someone with all permissions to connect this product again",
            );
        }
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "hub_unavailable",
            format!("{NAME} did not give the expected answer"),
            "Try again later. The log of this server says what went wrong.",
        )
    }
}

fn client() -> Result<&'static reqwest::Client, Failure> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(8))
                .build()
                .inspect_err(|error| tracing::error!(%error, "Cannot make calls"))
                .ok()
        })
        .as_ref()
        .ok_or_else(|| Failure::unexpected("this server cannot make calls"))
}

/// Calls to one Hub, and to nothing else.
pub(super) struct Caller {
    address: Url,
}

impl Caller {
    pub(super) fn new(address: &str) -> Result<Self, Failure> {
        let address = Url::parse(address).map_err(Failure::unexpected)?;
        Ok(Self { address })
    }

    pub(super) fn check(&self, url: &Url) -> Result<(), Failure> {
        if url.origin() == self.address.origin() {
            Ok(())
        } else {
            Err(Failure::unexpected("it points to another address"))
        }
    }

    async fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Failure> {
        let url = Url::parse(&request.uri().to_string()).map_err(Failure::unexpected)?;
        self.check(&url)?;
        let (parts, body) = request.into_parts();
        let mut answer = client()?
            .request(parts.method, url)
            .headers(parts.headers)
            .body(body)
            .send()
            .await
            .map_err(Failure::Unreachable)?;
        let mut response = Response::new(Vec::new());
        *response.status_mut() = answer.status();
        *response.headers_mut() = answer.headers().clone();
        while let Some(chunk) = answer.chunk().await.map_err(Failure::Unreachable)? {
            let body = response.body_mut();
            if body.len() + chunk.len() > MOST_BYTES {
                return Err(Failure::unexpected("the answer is too long"));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(response)
    }

    /// `secret` is the client secret of this product.
    pub(super) async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        secret: Option<&str>,
        body: &impl Serialize,
    ) -> Result<T, Failure> {
        let url = self.address.join(path).map_err(Failure::unexpected)?;
        let body = serde_json::to_vec(body).map_err(Failure::unexpected)?;
        let mut request = Request::builder()
            .method(method)
            .uri(url.as_str())
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(secret) = secret {
            let mut value = HeaderValue::try_from(format!("Bearer {secret}"))
                .map_err(|_| Failure::unexpected("the client secret is not valid"))?;
            value.set_sensitive(true);
            request = request.header(header::AUTHORIZATION, value);
        }
        let request = request.body(body).map_err(Failure::unexpected)?;
        let answer = self.send(request).await?;
        match answer.status() {
            status if status.is_success() => {
                // The error of the parser can repeat what it read.
                serde_json::from_slice(answer.body())
                    .map_err(|_| Failure::unexpected("the answer cannot be read"))
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Failure::Refused),
            status => Err(Failure::unexpected(status)),
        }
    }
}

impl<'c> AsyncHttpClient<'c> for Caller {
    type Error = Failure;
    type Future = Pin<Box<dyn Future<Output = Result<Response<Vec<u8>>, Failure>> + Send + 'c>>;

    fn call(&'c self, request: Request<Vec<u8>>) -> Self::Future {
        Box::pin(self.send(request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_only_the_approved_address() {
        let caller = Caller::new("http://10.0.0.5:8080").unwrap();
        let is_allowed = |url: &str| caller.check(&Url::parse(url).unwrap()).is_ok();
        assert!(is_allowed("http://10.0.0.5:8080/v1/oauth/token"));
        assert!(!is_allowed("http://10.0.0.5:5432/"));
        assert!(!is_allowed("https://10.0.0.5:8080/"));
        assert!(!is_allowed("http://127.0.0.1:8080/"));
        assert!(!is_allowed("file:///etc/passwd"));
    }
}
