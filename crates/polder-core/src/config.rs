//! Configuration, read from environment variables.

use std::net::{IpAddr, SocketAddr};

use axum::http::Uri;
use sqlx::postgres::PgConnectOptions;

use crate::auth;

#[derive(Debug, Clone)]
pub struct Config {
    /// `DATABASE_URL`
    pub database: PgConnectOptions,
    /// `LISTEN_ADDR`, for example `127.0.0.1:4100`
    pub listen_addr: SocketAddr,
    /// `PUBLIC_URL`, the address in the browser when it is not `LISTEN_ADDR`,
    /// for example `https://on-call.acme.example`. Written like a browser does.
    pub public_url: Option<String>,
    /// `OPEN_SIGN_UP`, only for Hub: whether anybody can make an organisation. Off unless it
    /// is `true`.
    pub open_sign_up: bool,
    /// `BETA_LIMITS`: whether there is a limit to what an organisation can keep, see
    /// [`crate::limits`]. Off unless it is `true`.
    pub beta_limits: bool,
    /// Only for Hub: where people sign up and in, from `GITHUB_CLIENT_ID` and
    /// `GITHUB_CLIENT_SECRET`, or from `OIDC_ISSUER`, `OIDC_CLIENT_ID` and
    /// `OIDC_CLIENT_SECRET`.
    pub provider: Option<Provider>,
}

/// Who says who someone is. Hub has one.
#[derive(Debug, Clone)]
pub enum Provider {
    GitHub(GitHubApp),
    Oidc(OidcApp),
}

impl Provider {
    /// What the accounts of people are kept under.
    pub fn id(&self) -> &str {
        match self {
            Self::GitHub(_) => "github",
            Self::Oidc(app) => &app.issuer,
        }
    }

    /// What people call it.
    pub fn name(&self) -> &str {
        match self {
            Self::GitHub(_) => "GitHub",
            Self::Oidc(app) => &app.name,
        }
    }
}

/// The client at an OpenID Connect provider. Its secret is never shown, also not by
/// `Debug`.
#[derive(Clone)]
pub struct OidcApp {
    /// Exactly as the provider writes it.
    pub issuer: String,
    pub client_id: String,
    client_secret: String,
    /// `OIDC_NAME`, for the button.
    pub name: String,
}

impl OidcApp {
    pub fn new(issuer: String, client_id: String, client_secret: String, name: String) -> Self {
        Self {
            issuer,
            client_id,
            client_secret,
            name,
        }
    }

    /// Only to send it.
    pub fn secret(&self) -> &str {
        &self.client_secret
    }
}

impl std::fmt::Debug for OidcApp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("OidcApp(..)")
    }
}

/// The OAuth app at GitHub. Its secret is never shown, also not by `Debug`.
#[derive(Clone)]
pub struct GitHubApp {
    pub client_id: String,
    client_secret: String,
    /// Where people sign in and codes are exchanged.
    pub site: String,
    /// Where GitHub says who someone is.
    pub api: String,
}

impl GitHubApp {
    pub fn new(client_id: String, client_secret: String) -> Self {
        Self {
            client_id,
            client_secret,
            site: "https://github.com".to_owned(),
            api: "https://api.github.com".to_owned(),
        }
    }

    /// For tests, which have a GitHub of their own.
    pub fn at(mut self, address: &str) -> Self {
        self.site = address.to_owned();
        self.api = address.to_owned();
        self
    }

    /// Only to send it.
    pub fn secret(&self) -> &str {
        &self.client_secret
    }
}

impl std::fmt::Debug for GitHubApp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("GitHubApp(..)")
    }
}

const SUITE_SECRET_LENGTH: usize = 32;

/// `SUITE_SECRET`: what Hub and every product know each other by. It is never shown, also
/// not by `Debug`.
#[derive(Clone)]
pub struct SuiteSecret(String);

impl SuiteSecret {
    /// Without spaces, because it also travels in a header.
    pub fn new(secret: impl Into<String>) -> Result<Self, ConfigError> {
        let secret = secret.into();
        if secret.len() < SUITE_SECRET_LENGTH || !secret.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(ConfigError::SuiteSecret);
        }
        Ok(Self(secret))
    }

    pub fn from_env() -> Result<Self, ConfigError> {
        Self::new(std::env::var("SUITE_SECRET").unwrap_or_default())
    }

    /// Only to send it.
    pub(crate) fn reveal(&self) -> &str {
        &self.0
    }

    /// Comparing hashes takes the same time however much of it is right.
    pub fn matches(&self, other: &str) -> bool {
        auth::hash(other) == auth::hash(&self.0)
    }
}

impl std::fmt::Debug for SuiteSecret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SuiteSecret(..)")
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    // The value is left out on purpose: DATABASE_URL holds a password.
    #[error("{0} is not valid")]
    Invalid(&'static str),
    #[error(
        "{0} is not valid. Use a scheme and a host without a path, \
         such as https://polder.acme.example"
    )]
    InvalidAddress(&'static str),
    #[error(
        "HUB_URL is not set. People sign in to every product with Polder Hub. Start Hub \
         first, and set HUB_URL to the address where people open it, such as \
         https://hub.acme.example"
    )]
    MissingHub,
    #[error("Set both GITHUB_CLIENT_ID and GITHUB_CLIENT_SECRET, or neither")]
    HalfGitHubApp,
    #[error("Set all of OIDC_ISSUER, OIDC_CLIENT_ID and OIDC_CLIENT_SECRET, or none")]
    HalfOidcApp,
    #[error("Set the GITHUB_ settings or the OIDC_ settings, not both")]
    TwoProviders,
    #[error("OIDC_ISSUER is not valid. Use an https address, such as https://login.acme.example")]
    InvalidIssuer,
    #[error(
        "SUITE_SECRET is not set or not valid. Use at least 32 characters without spaces, the \
         same for Polder Hub and every product. Make one with: openssl rand -hex 32"
    )]
    SuiteSecret,
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// `lookup` finds the value of an environment variable.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |name| lookup(name).ok_or(ConfigError::Missing(name));
        let set = |name| lookup(name).filter(|value: &String| !value.is_empty());
        let github = match (set("GITHUB_CLIENT_ID"), set("GITHUB_CLIENT_SECRET")) {
            (Some(id), Some(secret)) => Some(GitHubApp::new(id, secret)),
            (None, None) => None,
            _ => return Err(ConfigError::HalfGitHubApp),
        };
        let oidc = match (
            set("OIDC_ISSUER"),
            set("OIDC_CLIENT_ID"),
            set("OIDC_CLIENT_SECRET"),
        ) {
            (Some(issuer), Some(id), Some(secret)) => {
                if !is_protected_address(&issuer) {
                    return Err(ConfigError::InvalidIssuer);
                }
                let name = set("OIDC_NAME").unwrap_or_else(|| "single sign-on".to_owned());
                Some(OidcApp::new(issuer, id, secret, name))
            }
            (None, None, None) => None,
            _ => return Err(ConfigError::HalfOidcApp),
        };
        let is_on = |name| match lookup(name).as_deref() {
            None | Some("" | "false") => Ok(false),
            Some("true") => Ok(true),
            Some(_) => Err(ConfigError::Invalid(name)),
        };
        let provider = match (github, oidc) {
            (Some(_), Some(_)) => return Err(ConfigError::TwoProviders),
            (Some(app), None) => Some(Provider::GitHub(app)),
            (None, app) => app.map(Provider::Oidc),
        };
        Ok(Self {
            provider,
            database: get("DATABASE_URL")?
                .parse()
                .map_err(|_| ConfigError::Invalid("DATABASE_URL"))?,
            listen_addr: get("LISTEN_ADDR")?
                .parse()
                .map_err(|_| ConfigError::Invalid("LISTEN_ADDR"))?,
            public_url: lookup("PUBLIC_URL")
                .filter(|url| !url.is_empty())
                .map(|url| origin(&url).ok_or(ConfigError::InvalidAddress("PUBLIC_URL")))
                .transpose()?,
            open_sign_up: is_on("OPEN_SIGN_UP")?,
            beta_limits: is_on("BETA_LIMITS")?,
        })
    }
}

/// Only the scheme, host and port. The addresses in the configuration have no path, only
/// the program that runs every product gives each one, see [`crate::suite::all`].
pub fn origin(url: &str) -> Option<String> {
    let url: Uri = url.parse().ok()?;
    let scheme = url.scheme_str()?;
    let default_port = match scheme {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    if url.path() != "/" || url.query().is_some() || url.authority()?.as_str().contains('@') {
        return None;
    }
    let host = url.host().filter(|host| !host.is_empty())?.to_lowercase();
    Some(match url.port_u16().filter(|port| *port != default_port) {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    })
}

/// Whether traffic to an [`origin`] is encrypted, or does not leave this computer.
pub fn is_protected(origin: &str) -> bool {
    let Ok(url) = origin.parse::<Uri>() else {
        return false;
    };
    let host = url.host().unwrap_or_default();
    let ip = host.trim_matches(['[', ']']).parse::<IpAddr>();
    url.scheme_str() == Some("https") || host == "localhost" || ip.is_ok_and(|ip| ip.is_loopback())
}

/// [`is_protected`], for an address that may have a path.
pub fn is_protected_address(address: &str) -> bool {
    let Ok(url) = address.parse::<Uri>() else {
        return false;
    };
    match (url.scheme_str(), url.authority()) {
        (Some(scheme), Some(authority)) if !authority.as_str().contains('@') => {
            matches!(scheme, "http" | "https") && is_protected(&format!("{scheme}://{authority}"))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(database: Option<&str>, listen: Option<&str>) -> Result<Config, ConfigError> {
        Config::from_lookup(|name| {
            match name {
                "DATABASE_URL" => database,
                "LISTEN_ADDR" => listen,
                _ => None,
            }
            .map(str::to_owned)
        })
    }

    const DATABASE: Option<&str> = Some("postgres://polder:secret@localhost/polder");

    #[test]
    fn reads_valid_values() {
        let config = load(DATABASE, Some("127.0.0.1:4100")).unwrap();
        assert_eq!(config.listen_addr.port(), 4100);
        assert_eq!(config.database.get_database(), Some("polder"));
    }

    #[test]
    fn limits_are_off_unless_they_are_set() {
        let load = |limits: &str| {
            Config::from_lookup(|name| match name {
                "DATABASE_URL" => DATABASE.map(str::to_owned),
                "LISTEN_ADDR" => Some("127.0.0.1:4100".to_owned()),
                "BETA_LIMITS" => Some(limits.to_owned()),
                _ => None,
            })
        };
        assert!(!load("").unwrap().beta_limits);
        assert!(load("true").unwrap().beta_limits);
        assert!(load("yes").is_err());
    }

    #[test]
    fn a_public_url_is_an_address_without_a_path() {
        for (url, expected) in [
            (
                "https://On-Call.acme.example/",
                Some("https://on-call.acme.example"),
            ),
            ("https://acme.example:443", Some("https://acme.example")),
            ("http://localhost:4100", Some("http://localhost:4100")),
            ("https://acme.example/on-call", None),
            ("https://me@acme.example", None),
            ("ftp://acme.example", None),
            ("acme.example", None),
        ] {
            assert_eq!(origin(url).as_deref(), expected, "{url}");
        }
    }

    #[test]
    fn names_the_missing_variable() {
        let error = load(None, Some("127.0.0.1:4100")).unwrap_err();
        assert_eq!(error, ConfigError::Missing("DATABASE_URL"));
    }

    #[test]
    fn the_suite_secret_is_long_and_never_shown() {
        for wrong in [
            "",
            "short",
            &"x".repeat(31),
            &format!("{} x", "x".repeat(32)),
        ] {
            assert_eq!(
                SuiteSecret::new(wrong).unwrap_err(),
                ConfigError::SuiteSecret
            );
        }
        let text = "0123456789abcdef0123456789abcdef";
        let secret = SuiteSecret::new(text).unwrap();
        assert!(secret.matches(text));
        assert!(!secret.matches(&text[1..]));
        assert!(!format!("{secret:?}").contains(text));
    }

    #[test]
    fn github_needs_both_settings_and_never_shows_the_secret() {
        let load = |id: &str, secret: &str| {
            Config::from_lookup(|name| {
                Some(match name {
                    "DATABASE_URL" => DATABASE?.to_owned(),
                    "LISTEN_ADDR" => "127.0.0.1:4100".to_owned(),
                    "GITHUB_CLIENT_ID" => id.to_owned(),
                    "GITHUB_CLIENT_SECRET" => secret.to_owned(),
                    _ => return None,
                })
            })
        };
        assert!(load("", "").unwrap().provider.is_none());
        for (id, secret) in [("an-id", ""), ("", "a-github-secret")] {
            let error = load(id, secret).unwrap_err();
            assert_eq!(error, ConfigError::HalfGitHubApp);
            assert!(!format!("{error} {error:?}").contains("a-github-secret"));
        }
        let config = load("an-id", "a-github-secret").unwrap();
        assert!(!format!("{config:?}").contains("a-github-secret"));
        let Some(Provider::GitHub(app)) = config.provider else {
            panic!("not GitHub");
        };
        assert_eq!(app.site, "https://github.com");
    }

    #[test]
    fn hub_takes_an_oidc_provider_instead_of_github() {
        let load = |set: &[(&str, &str)]| {
            Config::from_lookup(|name| {
                let found = set.iter().find(|(found, _)| *found == name);
                match name {
                    "DATABASE_URL" => DATABASE.map(str::to_owned),
                    "LISTEN_ADDR" => Some("127.0.0.1:4100".to_owned()),
                    _ => found.map(|(_, value)| (*value).to_owned()),
                }
            })
        };
        let oidc = [
            ("OIDC_ISSUER", "https://login.acme.example/realms/acme"),
            ("OIDC_CLIENT_ID", "polder"),
            ("OIDC_CLIENT_SECRET", "an-oidc-secret"),
        ];
        let config = load(&oidc).unwrap();
        assert!(!format!("{config:?}").contains("an-oidc-secret"));
        let provider = config.provider.unwrap();
        assert_eq!(provider.id(), "https://login.acme.example/realms/acme");
        assert_eq!(provider.name(), "single sign-on");

        assert_eq!(load(&oidc[..2]).unwrap_err(), ConfigError::HalfOidcApp);
        let mut both = oidc.to_vec();
        both.extend([("GITHUB_CLIENT_ID", "an-id"), ("GITHUB_CLIENT_SECRET", "s")]);
        assert_eq!(load(&both).unwrap_err(), ConfigError::TwoProviders);
        for issuer in ["http://login.acme.example", "login.acme.example"] {
            let mut wrong = oidc;
            wrong[0].1 = issuer;
            assert_eq!(load(&wrong).unwrap_err(), ConfigError::InvalidIssuer);
        }
    }

    #[test]
    fn names_the_invalid_variable() {
        let error = load(DATABASE, Some("nonsense")).unwrap_err();
        assert_eq!(error, ConfigError::Invalid("LISTEN_ADDR"));
    }
}
