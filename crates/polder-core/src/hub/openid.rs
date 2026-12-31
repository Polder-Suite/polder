//! OpenID Connect, with the library that checks the answers.

use openidconnect::{
    AuthType, AuthorizationCode, ClientId, ClientSecret, CsrfToken, DiscoveryError,
    EndpointMaybeSet, EndpointNotSet, EndpointSet, IssuerUrl, Nonce, PkceCodeChallenge,
    PkceCodeVerifier, RedirectUrl, RequestTokenError, Scope, TokenResponse,
    core::{CoreAuthenticationFlow, CoreClient, CoreJwsSigningAlgorithm, CoreProviderMetadata},
};
use serde::{Deserialize, Serialize};

use super::{
    Connection,
    outgoing::{Caller, Failure},
};

/// Hub signs with this one, so nothing else is accepted.
const ALGORITHMS: [CoreJwsSigningAlgorithm; 1] = [CoreJwsSigningAlgorithm::EdDsa];

/// Who someone is in Hub.
#[derive(Serialize, Deserialize)]
pub(super) struct Who {
    pub issuer: String,
    pub subject: String,
    pub name: String,
    /// Their key there. It proves nothing about who they are here.
    pub login: String,
}

/// What must come back unchanged.
pub(super) struct Secrets<'a> {
    pub state: String,
    pub nonce: &'a str,
    pub verifier: &'a str,
}

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

/// Reads the addresses and keys of Hub. This happens every time, so that new keys work
/// at once and someone hears it when Hub is down.
pub(super) async fn discover(address: &str) -> Result<CoreProviderMetadata, Failure> {
    let http = Caller::new(address)?;
    let url = IssuerUrl::new(address.to_owned()).map_err(Failure::unexpected)?;
    let found = CoreProviderMetadata::discover_async(url, &http)
        .await
        .map_err(|error| match error {
            DiscoveryError::Request(failure) => failure,
            DiscoveryError::Response(status, ..) => Failure::unexpected(status),
            other => Failure::unexpected(other),
        })?;
    // The browser goes to this one. The others are checked for each call.
    http.check(found.authorization_endpoint().url())?;
    Ok(found)
}

async fn client(hub: &Connection, redirect_uri: String) -> Result<Client, Failure> {
    let redirect = RedirectUrl::new(redirect_uri).map_err(Failure::unexpected)?;
    let client = CoreClient::from_provider_metadata(
        discover(&hub.address).await?,
        ClientId::new(hub.client_id.clone()),
        Some(ClientSecret::new(hub.client_secret.clone())),
    );
    Ok(client
        .set_auth_type(AuthType::RequestBody)
        .set_redirect_uri(redirect))
}

/// The address where the browser must go.
pub(super) async fn sign_in_url(
    hub: &Connection,
    redirect_uri: String,
    secrets: Secrets<'_>,
) -> Result<String, Failure> {
    let client = client(hub, redirect_uri).await?;
    let nonce = Nonce::new(secrets.nonce.to_owned());
    let state = CsrfToken::new(secrets.state);
    let verifier = PkceCodeVerifier::new(secrets.verifier.to_owned());
    let (url, _, _) = client
        .authorize_url(
            CoreAuthenticationFlow::AuthorizationCode,
            || state,
            || nonce,
        )
        .add_scope(Scope::new("profile".to_owned()))
        .set_pkce_challenge(PkceCodeChallenge::from_code_verifier_sha256(&verifier))
        .url();
    Ok(url.into())
}

/// The library checks the signature, issuer, audience, nonce and end of the answer.
pub(super) async fn who_is(
    hub: &Connection,
    redirect_uri: String,
    nonce: &str,
    verifier: &str,
    code: &str,
) -> Result<Who, Failure> {
    let http = Caller::new(&hub.address)?;
    let client = client(hub, redirect_uri).await?;
    let answer = client
        .exchange_code(AuthorizationCode::new(code.to_owned()))
        .map_err(Failure::unexpected)?
        .set_pkce_verifier(PkceCodeVerifier::new(verifier.to_owned()))
        .request_async(&http)
        .await
        .map_err(|error| match error {
            RequestTokenError::Request(failure) => failure,
            RequestTokenError::ServerResponse(answer) => Failure::unexpected(answer.error()),
            // The details can repeat the answer, which holds the token.
            _ => Failure::unexpected("the answer cannot be read"),
        })?;
    let token = answer
        .id_token()
        .ok_or_else(|| Failure::unexpected("the answer does not say who this is"))?;
    let verifier = client.id_token_verifier().set_allowed_algs(ALGORITHMS);
    let claims = token
        .claims(&verifier, &Nonce::new(nonce.to_owned()))
        .map_err(Failure::unexpected)?;
    let login = claims
        .preferred_username()
        .map(|login| login.to_string())
        .unwrap_or_default();
    let name = claims.name().and_then(|name| name.get(None));
    let name = name.map_or_else(|| login.clone(), |name| name.trim().to_owned());
    Ok(Who {
        issuer: hub.address.clone(),
        subject: claims.subject().to_string(),
        name: name.chars().take(100).collect(),
        login,
    })
}
