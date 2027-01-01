//! The terms of one installation. Whoever runs Hub for others can say where their terms
//! of service and privacy statement are, with `TERMS_URL` and `PRIVACY_URL`. Then a new
//! account needs them accepted. Without both, nobody sees anything about terms.

use axum::http::StatusCode;
use polder_core::error::ApiError;
use serde::Serialize;
use sqlx::PgConnection;

#[derive(Clone, Serialize)]
pub struct Terms {
    pub terms_url: String,
    pub privacy_url: String,
}

impl Terms {
    /// `lookup` finds the value of an environment variable.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let read = |name| {
            let value = lookup(name).unwrap_or_default().trim().to_owned();
            // Never anything else, because the screens link to it.
            let is_address = value.starts_with("https://") || value.starts_with("http://");
            (!value.is_empty()).then_some((value, is_address))
        };
        match (read("TERMS_URL"), read("PRIVACY_URL")) {
            (Some((terms_url, true)), Some((privacy_url, true))) => Some(Self {
                terms_url,
                privacy_url,
            }),
            (None, None) => None,
            _ => {
                tracing::error!(
                    "Nobody is asked to accept any terms: set both TERMS_URL and PRIVACY_URL, \
                     each to an address that starts with https://"
                );
                None
            }
        }
    }
}

pub(crate) fn not_accepted() -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        "terms_not_accepted",
        "The terms of service are not accepted",
        "Accept them to make an account",
    )
}

/// Keeps that the person with this key accepted them just now.
pub(crate) async fn record(
    connection: &mut PgConnection,
    terms: &Terms,
    organisation_id: &str,
    key: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO terms_acceptances (person_id, terms_url, privacy_url)
         SELECT id, $3, $4 FROM people WHERE organisation_id = $1 AND key = $2
         ON CONFLICT (person_id) DO UPDATE
             SET terms_url = $3, privacy_url = $4, accepted_at = now()",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(&terms.terms_url)
    .bind(&terms.privacy_url)
    .execute(connection)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Terms;

    fn read(terms: &str, privacy: &str) -> Option<Terms> {
        Terms::from_lookup(|name| match name {
            "TERMS_URL" => Some(terms.to_owned()),
            "PRIVACY_URL" => Some(privacy.to_owned()),
            _ => None,
        })
    }

    #[test]
    fn needs_both_addresses() {
        let both = read(" https://a.example/terms ", "https://a.example/privacy");
        assert_eq!(
            both.map(|terms| terms.terms_url).as_deref(),
            Some("https://a.example/terms")
        );
        assert!(read("", "").is_none());
        assert!(read("https://a.example/terms", "").is_none());
        assert!(read("javascript:alert(1)", "https://a.example/privacy").is_none());
    }
}
