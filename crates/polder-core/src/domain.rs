//! Values that are checked once, when they are made, and are right from then on.
//!
//! A request holds plain text. Its handler makes these values from it, and everything
//! after that asks for the value and not for text, so that a check cannot be forgotten.
//! Nothing here knows about HTTP or the database, apart from how a value is stored.
//! What belongs to one product is made the same way in that product.

use std::fmt::{self, Display};

use serde::Serialize;

use crate::error::ApiError;

/// Why a value is refused, and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
    pub title: String,
    pub fix: String,
}

impl Invalid {
    pub fn new(title: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            fix: fix.into(),
        }
    }
}

impl Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}. {}", self.title, self.fix)
    }
}

impl std::error::Error for Invalid {}

impl From<Invalid> for ApiError {
    fn from(invalid: Invalid) -> Self {
        Self::invalid(invalid.title, invalid.fix)
    }
}

/// What every value here can do. The field stays private, so `parse` is the only way in.
macro_rules! text_value {
    ($name:ident $(<const $max:ident: usize>)?) => {
        impl $(<const $max: usize>)? $name $(<$max>)? {
            pub fn as_str(&self) -> &str {
                &self.0
            }

            pub fn into_string(self) -> String {
                self.0
            }
        }

        impl $(<const $max: usize>)? Display for $name $(<$max>)? {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        /// Like the text itself, because error messages quote with it.
        impl $(<const $max: usize>)? fmt::Debug for $name $(<$max>)? {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(&self.0, f)
            }
        }

        impl $(<const $max: usize>)? AsRef<str> for $name $(<$max>)? {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }
    };
}

/// What people and links call something. Keys become part of paths and commands, so
/// their form is strict.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct Key(String);
text_value!(Key);

impl Key {
    /// `what` has the key, such as `team`. It is only for the error.
    pub fn parse(what: &str, key: &str) -> Result<Self, Invalid> {
        let valid = (1..=64).contains(&key.len())
            && key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if valid {
            Ok(Self(key.to_owned()))
        } else {
            Err(Invalid::new(
                format!("{key:?} is not a valid key for a {what}"),
                "Use 1 to 64 lowercase letters, digits, hyphens or underscores",
            ))
        }
    }
}

/// The name of a person, team, schedule and so on: 1 to 100 characters, without spaces
/// around it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct Name(String);
text_value!(Name);

impl Name {
    pub const MAX: usize = 100;

    /// `what` is the field, such as `name`. It is only for the error.
    pub fn parse(what: &str, name: &str) -> Result<Self, Invalid> {
        let name = name.trim();
        if (1..=Self::MAX).contains(&name.chars().count()) {
            Ok(Self(name.to_owned()))
        } else {
            Err(Invalid::new(
                format!("The {what} is empty or too long"),
                format!("Use 1 to {} characters", Self::MAX),
            ))
        }
    }

    /// For a name that another server sent and that nobody here can correct: what is too
    /// long is cut off, and `otherwise` is used when nothing is left.
    pub fn shortened(name: &str, otherwise: &Key) -> Self {
        let short: String = name.trim().chars().take(Self::MAX).collect();
        match short.trim_end() {
            "" => Self(otherwise.0.clone()),
            name => Self(name.to_owned()),
        }
    }
}

/// An email address. Only a message that arrives proves that one works, so this refuses
/// no more than what can never be one.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct Email(String);
text_value!(Email);

impl Email {
    pub const MAX: usize = 254;

    pub fn parse(email: &str) -> Result<Self, Invalid> {
        let email = email.trim();
        let has_parts = email
            .rsplit_once('@')
            .is_some_and(|(user, host)| !user.is_empty() && !host.is_empty());
        let has_space = email.chars().any(|c| c.is_whitespace() || c.is_control());
        if has_parts && !has_space && email.chars().count() <= Self::MAX {
            Ok(Self(email.to_owned()))
        } else {
            // Without the address, because errors can end up in a log.
            Err(Invalid::new(
                "This is not an email address",
                format!(
                    "Send one such as noor@example.com, of at most {} characters",
                    Self::MAX
                ),
            ))
        }
    }

    /// Only spaces is the same as leaving it out.
    pub fn parse_optional(email: Option<&str>) -> Result<Option<Self>, Invalid> {
        email
            .filter(|email| !email.trim().is_empty())
            .map(Self::parse)
            .transpose()
    }
}

/// Text with something in it, of at most `MAX` characters and without spaces around it.
/// Give each use its own name, such as `type Title = Text<200>`.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct Text<const MAX: usize>(String);
text_value!(Text<const MAX: usize>);

impl<const MAX: usize> Text<MAX> {
    pub fn parse(what: &str, text: &str) -> Result<Self, Invalid> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Invalid::new(
                format!("The {what} is empty"),
                format!("Send a {what}"),
            ));
        }
        check_length(what, text, MAX)?;
        Ok(Self(text.to_owned()))
    }

    /// Only spaces is the same as leaving it out.
    pub fn parse_optional(what: &str, text: Option<&str>) -> Result<Option<Self>, Invalid> {
        text.filter(|text| !text.trim().is_empty())
            .map(|text| Self::parse(what, text))
            .transpose()
    }
}

/// Text that may be empty and is kept exactly as it was sent, such as a description in
/// Markdown, of at most `MAX` characters.
#[derive(Clone, Default, PartialEq, Eq, Hash, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct FreeText<const MAX: usize>(String);
text_value!(FreeText<const MAX: usize>);

impl<const MAX: usize> FreeText<MAX> {
    pub fn parse(what: &str, text: impl Into<String>) -> Result<Self, Invalid> {
        let text = text.into();
        check_length(what, &text, MAX)?;
        Ok(Self(text))
    }
}

fn check_length(what: &str, text: &str, max: usize) -> Result<(), Invalid> {
    if text.chars().count() > max {
        return Err(Invalid::new(
            format!("The {what} is too long"),
            format!("Use at most {max} characters"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_fits_in_a_path() {
        for key in ["a", "checkout-api", "e_visser2", &"a".repeat(64)] {
            assert_eq!(Key::parse("team", key).unwrap().as_str(), key);
        }
        for key in ["", "Team", "a b", "a/b", "é", " a", &"a".repeat(65)] {
            let error = Key::parse("team", key).unwrap_err();
            assert!(error.title.ends_with("is not a valid key for a team"));
        }
    }

    #[test]
    fn a_name_is_trimmed_and_counted_in_characters() {
        assert_eq!(Name::parse("name", "  Noor ").unwrap().as_str(), "Noor");
        assert!(Name::parse("name", &"é".repeat(100)).is_ok());
        assert!(Name::parse("name", &"é".repeat(101)).is_err());
        assert!(Name::parse("name", " \n").is_err());
        let name = Name::parse("name", "Noor").unwrap();
        assert_eq!(format!("{name} {name:?}"), "Noor \"Noor\"");
    }

    #[test]
    fn a_name_from_elsewhere_is_made_to_fit() {
        let key = Key::parse("person", "noor").unwrap();
        let of = |name: &str| Name::shortened(name, &key).into_string();
        assert_eq!(of(" Noor "), "Noor");
        assert_eq!(of("  "), "noor");
        assert_eq!(of(&"é".repeat(500)), "é".repeat(100));
        assert_eq!(of(&format!("{} b", "a".repeat(99))), "a".repeat(99));
    }

    #[test]
    fn an_email_has_two_parts_and_an_end() {
        assert_eq!(Email::parse(" n@a.nl ").unwrap().as_str(), "n@a.nl");
        let long = format!("{}@a.nl", "n".repeat(250));
        for email in [
            "",
            "noor",
            "@a.nl",
            "noor@",
            "no or@a.nl",
            "n@a\n.nl",
            &long,
        ] {
            let error = Email::parse(email).unwrap_err();
            assert_eq!(error.title, "This is not an email address");
        }
        assert_eq!(Email::parse_optional(Some("  ")), Ok(None));
        assert_eq!(Email::parse_optional(None), Ok(None));
        assert!(Email::parse_optional(Some("noor")).is_err());
    }

    #[test]
    fn text_has_a_most_and_says_which_field_is_wrong() {
        type Title = Text<5>;
        assert_eq!(Title::parse("title", " abcde ").unwrap().as_str(), "abcde");
        let error = Title::parse("title", "abcdef").unwrap_err();
        assert_eq!(
            error.to_string(),
            "The title is too long. Use at most 5 characters"
        );
        let error = Title::parse("title", "  ").unwrap_err();
        assert_eq!(error.to_string(), "The title is empty. Send a title");
        assert_eq!(Title::parse_optional("title", Some(" ")), Ok(None));

        type Body = FreeText<5>;
        assert_eq!(Body::parse("body", " a\n").unwrap().as_str(), " a\n");
        assert!(Body::parse("body", "").is_ok());
        assert!(Body::parse("body", "abcdef").is_err());
    }
}
