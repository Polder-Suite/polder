//! OpenID Connect, with the library that checks the answers.

use openidconnect::{
    AdditionalProviderMetadata, AuthType, AuthorizationCode, ClientId, ClientSecret, CsrfToken,
    DiscoveryError, EndpointMaybeSet, EndpointNotSet, EndpointSet, IssuerUrl, Nonce,
    PkceCodeChallenge, PkceCodeVerifier, ProviderMetadata, RedirectUrl, RequestTokenError, Scope,
    TokenResponse,
    core::{
        CoreAuthDisplay, CoreAuthenticationFlow, CoreClaimName, CoreClaimType, CoreClient,
        CoreClientAuthMethod, CoreErrorResponseType, CoreGrantType, CoreJsonWebKey,
        CoreJweContentEncryptionAlgorithm, CoreJweKeyManagementAlgorithm, CoreJwsSigningAlgorithm,
        CoreResponseMode, CoreResponseType, CoreSubjectIdentifierType,
    },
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

/// What Hub calls itself, next to what the standard has.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct HubMetadata {
    polder_hub_id: String,
}

impl AdditionalProviderMetadata for HubMetadata {}

type Metadata = ProviderMetadata<
    HubMetadata,
    CoreAuthDisplay,
    CoreClientAuthMethod,
    CoreClaimName,
    CoreClaimType,
    CoreGrantType,
    CoreJweContentEncryptionAlgorithm,
    CoreJweKeyManagementAlgorithm,
    CoreJsonWebKey,
    CoreResponseMode,
    CoreResponseType,
    CoreSubjectIdentifierType,
>;

/// Reads the addresses of Hub. This happens every time, so that someone hears it when Hub
/// is down, or when it is not the Hub that this product knows.
pub(super) async fn discover(address: &str, hub_id: Option<&str>) -> Result<Metadata, Failure> {
    let http = Caller::new(address)?;
    let url = IssuerUrl::new(address.to_owned()).map_err(Failure::unexpected)?;
    let found = Metadata::discover_async(url, &http)
        .await
        .map_err(|error| match error {
            DiscoveryError::Request(failure) => failure,
            DiscoveryError::Response(status, ..) => Failure::unexpected(status),
            other => Failure::unexpected(other),
        })?;
    let found_id = &found.additional_metadata().polder_hub_id;
    if hub_id.is_some_and(|expected| expected != found_id) {
        return Err(Failure::AnotherHub);
    }
    // The browser goes to this one. The others are checked for each call.
    http.check(found.authorization_endpoint().url())?;
    Ok(found)
}

async fn client(address: &str, hub: &Connection, redirect_uri: String) -> Result<Client, Failure> {
    let redirect = RedirectUrl::new(redirect_uri).map_err(Failure::unexpected)?;
    let found = discover(address, Some(&hub.hub_id)).await?;
    // Only the keys from when an administrator approved this product count.
    let client = CoreClient::from_provider_metadata(
        found.set_jwks(hub.keys.0.clone()),
        ClientId::new(hub.client_id.clone()),
        Some(ClientSecret::new(hub.client_secret.clone())),
    );
    Ok(client
        .set_auth_type(AuthType::RequestBody)
        .set_redirect_uri(redirect))
}

/// The address where the browser must go.
pub(super) async fn sign_in_url(
    address: &str,
    hub: &Connection,
    redirect_uri: String,
    secrets: Secrets<'_>,
) -> Result<String, Failure> {
    let client = client(address, hub, redirect_uri).await?;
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
    address: &str,
    hub: &Connection,
    redirect_uri: String,
    nonce: &str,
    verifier: &str,
    code: &str,
) -> Result<Who, Failure> {
    let http = Caller::new(address)?;
    let client = client(address, hub, redirect_uri).await?;
    let answer = client
        .exchange_code(AuthorizationCode::new(code.to_owned()))
        .map_err(Failure::unexpected)?
        .set_pkce_verifier(PkceCodeVerifier::new(verifier.to_owned()))
        .request_async(&http)
        .await
        .map_err(|error| match error {
            RequestTokenError::Request(failure) => failure,
            RequestTokenError::ServerResponse(answer) => match answer.error() {
                CoreErrorResponseType::InvalidClient => Failure::Refused,
                other => Failure::unexpected(other),
            },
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
        subject: claims.subject().to_string(),
        name: name.chars().take(100).collect(),
        login,
    })
}
