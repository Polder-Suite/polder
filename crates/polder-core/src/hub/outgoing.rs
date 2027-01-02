//! Calls to other servers: from a product to Hub, and from Hub to GitHub.
//!
//! A call only goes to the address it was made for, follows no redirects and stops after a
//! few seconds. Every failed call to Hub gets the same message, so that it tells nothing
//! about what is there.

use std::{pin::Pin, sync::OnceLock, time::Duration};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderValue, Method, Request, Response, StatusCode, Uri, header},
};
use openidconnect::{AsyncHttpClient, url::Url};
use serde::{Serialize, de::DeserializeOwned};
use tower::ServiceExt;

use super::NAME;
use crate::error::ApiError;

const TIMEOUT: Duration = Duration::from_secs(8);
/// More than any provider needs.
const MOST_BYTES: usize = 4 * 1024 * 1024;
/// Enough for hundreds of thousands of people. When Hub says more than this, nobody who is
/// blocked there loses access here, so it is far more than an installation has.
const MOST_BYTES_OF_HUB: usize = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub(super) enum Failure {
    #[error("it does not answer")]
    Unreachable(#[source] reqwest::Error),
    #[error("it refused this product")]
    Refused,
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
        if matches!(self, Self::Refused) {
            return ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "hub_refused",
                format!("{NAME} refused this product"),
                "Ask whoever runs the server. SUITE_SECRET must be the same for Hub and \
                 this product, and Hub needs the address of this product.",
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
                .timeout(TIMEOUT)
                .build()
                .inspect_err(|error| tracing::error!(%error, "Cannot make calls"))
                .ok()
        })
        .as_ref()
        .ok_or_else(|| Failure::unexpected("this server cannot make calls"))
}

/// One call to `address`, and to nothing else. The error says what went wrong, for the
/// log. It does not repeat the headers or the body.
pub async fn call(address: &str, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, String> {
    let answer = async { Caller::new(address)?.send(request).await };
    answer.await.map_err(|failure| format!("{failure:?}"))
}

/// Calls to one server, and to nothing else.
pub(super) struct Caller {
    address: Url,
    /// The server at that address, when it runs in this program.
    local: Option<Router>,
}

impl Caller {
    pub(super) fn new(address: &str) -> Result<Self, Failure> {
        let address = Url::parse(address).map_err(Failure::unexpected)?;
        Ok(Self {
            address,
            local: None,
        })
    }

    /// Hands every call to this router, when there is one.
    pub(super) fn or_local(mut self, local: Option<&Router>) -> Self {
        self.local = local.cloned();
        self
    }

    pub(super) fn check(&self, url: &Url) -> Result<(), Failure> {
        if url.origin() == self.address.origin() {
            Ok(())
        } else {
            Err(Failure::unexpected("it points to another address"))
        }
    }

    async fn send(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, Failure> {
        self.send_for(request, MOST_BYTES).await
    }

    /// The answer has at most `most_bytes`.
    async fn send_for(
        &self,
        request: Request<Vec<u8>>,
        most_bytes: usize,
    ) -> Result<Response<Vec<u8>>, Failure> {
        let url = Url::parse(&request.uri().to_string()).map_err(Failure::unexpected)?;
        self.check(&url)?;
        if let Some(local) = &self.local {
            return tokio::time::timeout(
                TIMEOUT,
                hand_over(local.clone(), url, request, most_bytes),
            )
            .await
            .map_err(|_| Failure::unexpected("it does not answer in time"))?;
        }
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
            if body.len() + chunk.len() > most_bytes {
                return Err(Failure::unexpected("the answer is too long"));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(response)
    }

    /// `secret` is `SUITE_SECRET`.
    pub(super) async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        secret: &str,
    ) -> Result<T, Failure> {
        let answer = self.ask(Method::GET, path, secret, Vec::new()).await?;
        // The error of the parser can repeat what it read.
        serde_json::from_slice(answer.body())
            .map_err(|_| Failure::unexpected("the answer cannot be read"))
    }

    /// Like `get`, but sends `body` and expects no answer.
    pub(super) async fn put(
        &self,
        path: &str,
        secret: &str,
        body: &impl Serialize,
    ) -> Result<(), Failure> {
        let body = serde_json::to_vec(body).map_err(Failure::unexpected)?;
        self.ask(Method::PUT, path, secret, body).await?;
        Ok(())
    }

    /// The answer, when it is a success.
    async fn ask(
        &self,
        method: Method,
        path: &str,
        secret: &str,
        body: Vec<u8>,
    ) -> Result<Response<Vec<u8>>, Failure> {
        let url = self.address.join(path).map_err(Failure::unexpected)?;
        let mut value = HeaderValue::try_from(format!("Bearer {secret}"))
            .map_err(|_| Failure::unexpected("SUITE_SECRET cannot be sent"))?;
        value.set_sensitive(true);
        let request = Request::builder()
            .method(method)
            .uri(url.as_str())
            .header(header::AUTHORIZATION, value)
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .map_err(Failure::unexpected)?;
        let answer = self.send_for(request, MOST_BYTES_OF_HUB).await?;
        match answer.status() {
            status if status.is_success() => Ok(answer),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Failure::Refused),
            status => Err(Failure::unexpected(status)),
        }
    }
}

/// A call to a server in this program. It gets what a server on the network would get.
async fn hand_over(
    router: Router,
    url: Url,
    request: Request<Vec<u8>>,
    most_bytes: usize,
) -> Result<Response<Vec<u8>>, Failure> {
    let (mut parts, body) = request.into_parts();
    let path =
        &url[openidconnect::url::Position::BeforePath..openidconnect::url::Position::AfterQuery];
    parts.uri = path.parse::<Uri>().map_err(Failure::unexpected)?;
    let request = Request::from_parts(parts, Body::from(body));
    let Ok(answer) = router.oneshot(request).await;
    let (parts, body) = answer.into_parts();
    let body = to_bytes(body, most_bytes)
        .await
        .map_err(|_| Failure::unexpected("the answer is too long"))?;
    Ok(Response::from_parts(parts, body.into()))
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
