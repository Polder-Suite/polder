//! Configuration, read from environment variables.

use std::net::SocketAddr;

use sqlx::postgres::PgConnectOptions;

#[derive(Debug, Clone)]
pub struct Config {
    /// `DATABASE_URL`
    pub database: PgConnectOptions,
    /// `LISTEN_ADDR`, for example `127.0.0.1:4100`
    pub listen_addr: SocketAddr,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    // The value is left out on purpose: DATABASE_URL holds a password.
    #[error("{0} is not valid")]
    Invalid(&'static str),
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |name| lookup(name).ok_or(ConfigError::Missing(name));
        Ok(Self {
            database: get("DATABASE_URL")?
                .parse()
                .map_err(|_| ConfigError::Invalid("DATABASE_URL"))?,
            listen_addr: get("LISTEN_ADDR")?
                .parse()
                .map_err(|_| ConfigError::Invalid("LISTEN_ADDR"))?,
        })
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
    fn names_the_missing_variable() {
        let error = load(None, Some("127.0.0.1:4100")).unwrap_err();
        assert_eq!(error, ConfigError::Missing("DATABASE_URL"));
    }

    #[test]
    fn names_the_invalid_variable() {
        let error = load(DATABASE, Some("nonsense")).unwrap_err();
        assert_eq!(error, ConfigError::Invalid("LISTEN_ADDR"));
    }
}
