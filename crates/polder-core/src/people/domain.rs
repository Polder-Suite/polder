//! What is true of a person, whoever asks.

use serde::Serialize;

use crate::domain::{Email, Invalid, Name};

/// What can be changed about a person. Their key never changes.
#[derive(Debug, Serialize)]
pub(super) struct Details {
    pub name: Name,
    pub email: Option<Email>,
}

impl Details {
    pub fn parse(name: &str, email: Option<&str>) -> Result<Self, Invalid> {
        Ok(Self {
            name: Name::parse("name", name)?,
            email: Email::parse_optional(email)?,
        })
    }
}
