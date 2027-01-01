//! What a link is, whoever asks.

use std::fmt::{self, Display};

use polder_core::{auth, error::ApiError};

/// The hash of the secret of a link, as text. The secret itself is never kept. This is no
/// proof that there is such a link.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::Type)]
#[sqlx(transparent)]
pub(crate) struct LinkHash(String);

impl LinkHash {
    pub(crate) fn of(secret: &str) -> Self {
        Self(
            auth::hash(secret)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        )
    }

    /// One that was written with `Display` before.
    pub(crate) fn read(stored: &str) -> Self {
        Self(stored.to_owned())
    }
}

impl Display for LinkHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One answer for every link that does not work, so that it tells nothing.
pub(crate) fn not_valid() -> ApiError {
    ApiError::not_found(
        "This link does not work",
        "It may be used, withdrawn or too old. Ask for a new one.",
    )
}
