//! What is true of a workspace, whoever asks.

use polder_core::domain::{Invalid, Name};
use serde::Serialize;

/// What can be changed about a workspace. Its key never changes.
#[derive(Debug, Serialize)]
pub(super) struct Details {
    pub name: Name,
    /// Leaving it out keeps what it is, and makes a new one open.
    pub private: Option<bool>,
}

impl Details {
    pub fn parse(name: &str, private: Option<bool>) -> Result<Self, Invalid> {
        Ok(Self {
            name: Name::parse("name", name)?,
            private,
        })
    }
}
