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
    /// `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET`, only for Hub: signing up and in
    /// with GitHub.
    pub github: Option<GitHubApp>,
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
        Ok(Self {
            github,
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
            open_sign_up: match lookup("OPEN_SIGN_UP").as_deref() {
                None | Some("" | "false") => false,
                Some("true") => true,
                Some(_) => return Err(ConfigError::Invalid("OPEN_SIGN_UP")),
            },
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
        assert!(load("", "").unwrap().github.is_none());
        for (id, secret) in [("an-id", ""), ("", "a-github-secret")] {
            let error = load(id, secret).unwrap_err();
            assert_eq!(error, ConfigError::HalfGitHubApp);
            assert!(!format!("{error} {error:?}").contains("a-github-secret"));
        }
        let config = load("an-id", "a-github-secret").unwrap();
        assert!(!format!("{config:?}").contains("a-github-secret"));
        assert_eq!(config.github.unwrap().site, "https://github.com");
    }

    #[test]
    fn names_the_invalid_variable() {
        let error = load(DATABASE, Some("nonsense")).unwrap_err();
        assert_eq!(error, ConfigError::Invalid("LISTEN_ADDR"));
    }
}
