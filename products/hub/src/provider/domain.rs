//! Who the provider says someone is, and what they came for.

use std::fmt::{self, Display};

use polder_core::domain::{Invalid, Key, Name};
use serde::{Deserialize, Serialize};

use crate::invitations::LinkHash;

/// What someone is called at the provider. It can change and be taken by somebody else,
/// so it never says who someone is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(try_from = "String")]
#[sqlx(transparent)]
pub(super) struct Login(String);

impl TryFrom<String> for Login {
    type Error = Invalid;

    fn try_from(login: String) -> Result<Self, Invalid> {
        if login.trim().is_empty() {
            return Err(Invalid::new("The login is empty", "Start again"));
        }
        Ok(Self(login))
    }
}

impl Login {
    /// A valid key for a person. Of an email address only the part before the @.
    pub fn key(&self) -> Result<Key, Invalid> {
        let key: String = self
            .0
            .split('@')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(64)
            .collect();
        Key::parse("person", if key.is_empty() { "user" } else { &key })
    }

    /// Short enough to be the name of a person or organisation, with room for a number.
    pub fn short(&self) -> String {
        self.0.trim().chars().take(90).collect()
    }
}

/// Someone at the provider. Only the subject says who.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Who {
    /// The provider, as [`polder_core::config::Provider::id`].
    pub provider: String,
    pub subject: String,
    pub login: Login,
    pub name: Option<String>,
}

impl Who {
    /// The name of the person here: the one at the provider, or else the login.
    pub fn name(&self) -> Result<Name, Invalid> {
        let name = self.name.as_deref().map(str::trim).unwrap_or_default();
        let key = self.login.key()?;
        Ok(if name.is_empty() {
            Name::shortened(&self.login.short(), &key)
        } else {
            Name::shortened(name, &key)
        })
    }
}

/// What a flow is for, kept with it on the server while the browser is at the provider.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Wanted {
    SignIn,
    /// The hash of the secret, because the secret is not kept, like with the link itself,
    /// and whether the terms were accepted.
    Invitation {
        hash: LinkHash,
        accepted: bool,
    },
    /// The first account, with the name of its organisation. The setup code was right.
    Setup(Name),
}

impl Wanted {
    /// The opposite of `Display`.
    pub fn read(stored: &str) -> Result<Self, Invalid> {
        let invitation = |hash, accepted| Self::Invitation {
            hash: LinkHash::read(hash),
            accepted,
        };
        Ok(match stored.split_once(':') {
            Some(("invitation", hash)) => invitation(hash, false),
            Some(("accepted", hash)) => invitation(hash, true),
            Some(("setup", name)) => Self::Setup(Name::parse("organisation", name)?),
            _ => Self::SignIn,
        })
    }
}

impl Display for Wanted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SignIn => Ok(()),
            Self::Invitation { hash, accepted } => {
                let what = if *accepted { "accepted" } else { "invitation" };
                write!(f, "{what}:{hash}")
            }
            Self::Setup(name) => write!(f, "setup:{name}"),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn who(login: &str, name: Option<&str>) -> Who {
        Who {
            provider: "github".to_owned(),
            subject: "1".to_owned(),
            login: Login::try_from(login.to_owned()).unwrap(),
            name: name.map(str::to_owned),
        }
    }

    #[test]
    fn a_login_gives_a_key_and_a_name_that_fit() {
        for (login, name, key, called) in [
            ("Noor-Dev", None, "noor-dev", "Noor-Dev"),
            ("noor", Some("  "), "noor", "noor"),
            ("noor", Some(" Noor de Vries "), "noor", "Noor de Vries"),
            ("é", None, "user", "é"),
            ("noor@acme.example", None, "noor", "noor@acme.example"),
        ] {
            let who = who(login, name);
            assert_eq!(who.login.key().unwrap().as_str(), key);
            assert_eq!(who.name().unwrap().as_str(), called);
        }
        let long = who(&"N".repeat(200), Some(&"é".repeat(200)));
        assert_eq!(long.login.key().unwrap().as_str(), "n".repeat(64));
        assert_eq!(long.login.short(), "N".repeat(90));
        assert_eq!(long.name().unwrap().as_str(), "é".repeat(100));
        assert!(Login::try_from(" ".to_owned()).is_err());
    }

    #[test]
    fn who_someone_is_survives_naming_the_organisation() {
        let stored = serde_json::to_string(&who("noor", Some("Noor"))).unwrap();
        let read: Who = serde_json::from_str(&stored).unwrap();
        assert_eq!(
            (read.subject.as_str(), read.login.short().as_str()),
            ("1", "noor")
        );
        assert!(
            serde_json::from_str::<Who>(
                r#"{"provider":"github","subject":"1","login":"","name":null}"#
            )
            .is_err()
        );
    }

    #[test]
    fn what_someone_came_for_is_read_back_as_it_was_kept() {
        let name = Name::parse("organisation", "setup: Acme").unwrap();
        let hash = LinkHash::of("secret");
        let invitation = |accepted| Wanted::Invitation {
            hash: hash.clone(),
            accepted,
        };
        for (wanted, stored) in [
            (Wanted::SignIn, String::new()),
            (Wanted::Setup(name), "setup:setup: Acme".to_owned()),
            (invitation(false), format!("invitation:{hash}")),
            (invitation(true), format!("accepted:{hash}")),
        ] {
            assert_eq!(wanted.to_string(), stored);
            assert_eq!(Wanted::read(&stored), Ok(wanted));
        }
        assert!(Wanted::read("setup:").is_err());
    }
}
