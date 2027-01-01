//! Asking an OpenID Connect provider who someone is, with the authorization code flow and
//! PKCE. The library checks the answers. Nothing of the provider is kept but `sub` and the
//! name.

use std::pin::Pin;

use axum::http::{Request, Response};
use openidconnect::{
    AsyncHttpClient, AuthType, AuthorizationCode, ClientId, ClientSecret, CsrfToken,
    EndpointMaybeSet, EndpointNotSet, EndpointSet, IssuerUrl, Nonce, PkceCodeChallenge,
    PkceCodeVerifier, RedirectUrl, Scope, TokenResponse,
    core::{
        CoreAuthenticationFlow, CoreClient, CoreClientAuthMethod, CoreJwsSigningAlgorithm,
        CoreProviderMetadata,
    },
};
use polder_core::{
    auth,
    config::{OidcApp, is_protected_address},
    error::ApiError,
    hub::call,
};

use super::{
    domain::{Login, Who},
    refused, unavailable,
};

/// Only ones with a public key, so that an ID token is never checked with the secret.
const ALGORITHMS: [CoreJwsSigningAlgorithm; 9] = [
    CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,
    CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha384,
    CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha512,
    CoreJwsSigningAlgorithm::RsaSsaPssSha256,
    CoreJwsSigningAlgorithm::RsaSsaPssSha384,
    CoreJwsSigningAlgorithm::RsaSsaPssSha512,
    CoreJwsSigningAlgorithm::EcdsaP256Sha256,
    CoreJwsSigningAlgorithm::EcdsaP384Sha384,
    CoreJwsSigningAlgorithm::EdDsa,
];

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct CallFailed(String);

/// Calls to the provider. Its addresses can be on several hosts, and all of them must be
/// protected, because the secret goes to one of them.
struct Caller;

impl<'c> AsyncHttpClient<'c> for Caller {
    type Error = CallFailed;
    type Future = Pin<Box<dyn Future<Output = Result<Response<Vec<u8>>, CallFailed>> + Send + 'c>>;

    fn call(&'c self, request: Request<Vec<u8>>) -> Self::Future {
        Box::pin(async move {
            let address = request.uri().to_string();
            if !is_protected_address(&address) {
                return Err(CallFailed("an address is not https".to_owned()));
            }
            call(&address, request).await.map_err(CallFailed)
        })
    }
}

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// Reads the addresses and public keys of the provider. This happens every time, so that
/// a change of keys there needs nothing here.
async fn client(app: &OidcApp, redirect_uri: &str) -> Result<Client, ApiError> {
    let failed = |cause: &str| unavailable(&app.name, cause);
    let issuer = IssuerUrl::new(app.issuer.clone()).map_err(|_| failed("OIDC_ISSUER"))?;
    let redirect =
        RedirectUrl::new(redirect_uri.to_owned()).map_err(|_| failed("the redirect URL"))?;
    let found = CoreProviderMetadata::discover_async(issuer, &Caller)
        .await
        .map_err(|error| failed(&format!("{error:?}")))?;
    if !is_protected_address(found.authorization_endpoint().as_str()) {
        return Err(failed("the authorization address is not https"));
    }
    // Basic is what a provider takes when it says nothing.
    let takes_basic = found
        .token_endpoint_auth_methods_supported()
        .is_none_or(|methods| methods.contains(&CoreClientAuthMethod::ClientSecretBasic));
    let mut client = CoreClient::from_provider_metadata(
        found,
        ClientId::new(app.client_id.clone()),
        Some(ClientSecret::new(app.secret().to_owned())),
    )
    .set_redirect_uri(redirect);
    if !takes_basic {
        client = client.set_auth_type(AuthType::RequestBody);
    }
    Ok(client)
}

/// Made from the verifier, which only this server knows, so that it need not be kept.
fn nonce(verifier: &str) -> Nonce {
    let hash = auth::hash(&format!("nonce {verifier}"));
    Nonce::new(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The address where the browser must go.
pub(super) async fn sign_in_url(
    app: &OidcApp,
    redirect_uri: &str,
    state: String,
    verifier: &str,
) -> Result<String, ApiError> {
    let client = client(app, redirect_uri).await?;
    let nonce = nonce(verifier);
    let verifier = PkceCodeVerifier::new(verifier.to_owned());
    let (url, _, _) = client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            || CsrfToken::new(state),
            || nonce,
        )
        .add_scope(Scope::new("profile".to_owned()))
        .set_pkce_challenge(PkceCodeChallenge::from_code_verifier_sha256(&verifier))
        .url();
    Ok(url.into())
}

/// The library checks the signature, issuer, audience, nonce and end of the ID token.
pub(super) async fn who_is(
    app: &OidcApp,
    redirect_uri: &str,
    verifier: &str,
    code: &str,
) -> Result<Who, ApiError> {
    let failed = |cause: &str| unavailable(&app.name, cause);
    let client = client(app, redirect_uri).await?;
    let answer = client
        .exchange_code(AuthorizationCode::new(code.to_owned()))
        .map_err(|_| failed("there is no token address"))?
        .set_pkce_verifier(PkceCodeVerifier::new(verifier.to_owned()))
        .request_async(&Caller)
        .await
        .map_err(|error| match error {
            openidconnect::RequestTokenError::ServerResponse(answer) => {
                tracing::warn!(error = %answer.error(), "The sign-in provider refused");
                refused(&app.name)
            }
            openidconnect::RequestTokenError::Request(cause) => failed(&cause.0),
            // The details can repeat the answer, which holds the token.
            _ => failed("the answer cannot be read"),
        })?;
    let token = answer
        .id_token()
        .ok_or_else(|| failed("the answer does not say who this is"))?;
    let checker = client.id_token_verifier().set_allowed_algs(ALGORITHMS);
    let claims = token
        .claims(&checker, &nonce(verifier))
        .map_err(|error| failed(&error.to_string()))?;
    let name = claims
        .name()
        .and_then(|name| name.get(None))
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty());
    // Not every provider has a `preferred_username`.
    let login = claims
        .preferred_username()
        .map(|login| login.trim().to_owned())
        .filter(|login| !login.is_empty())
        .or_else(|| name.clone())
        .unwrap_or_else(|| "user".to_owned());
    let login = Login::try_from(login).map_err(|_| failed("there is no login"))?;
    Ok(Who {
        provider: app.issuer.clone(),
        subject: claims.subject().to_string(),
        login,
        name,
    })
}
