//! What is true of a page, whoever asks.

use polder_core::domain::{FreeText, Invalid, Key, Text};
use serde::{Deserialize, Serialize};

use super::{edits::normalize, emoji::Emoji};
use crate::shared::Note;

/// The most characters in the body of a page.
pub(super) const MAX_BODY: usize = 100_000;

pub(crate) type Title = Text<200>;

/// Markdown, kept as it was sent apart from the line endings.
pub(crate) type PageBody = FreeText<MAX_BODY>;

pub(super) fn title_of(title: &str) -> Result<Title, Invalid> {
    Title::parse("title", title)
}

/// The text of a page with one kind of line ending.
pub(super) fn body_of(text: &str) -> Result<PageBody, Invalid> {
    PageBody::parse("body", normalize(text))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Page,
    Runbook,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Runbook => "runbook",
        }
    }
}

/// From the database.
impl TryFrom<String> for Kind {
    type Error = Invalid;

    fn try_from(kind: String) -> Result<Self, Invalid> {
        [Self::Page, Self::Runbook]
            .into_iter()
            .find(|known| known.as_str() == kind)
            .ok_or_else(|| Invalid::new(format!("{kind:?} is not a kind"), "Use page or runbook"))
    }
}

/// The keys of the services that a page is about, each of them once.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent, no_pg_array)]
pub(crate) struct Services(Vec<Key>);

impl Services {
    const MAX: usize = 20;

    pub fn parse(asked: &[String]) -> Result<Self, Invalid> {
        if asked.len() > Self::MAX {
            return Err(Invalid::new(
                "There are too many services",
                format!("Use at most {} services", Self::MAX),
            ));
        }
        let mut services = Vec::new();
        for service in asked {
            let service = Key::parse("service", service)?;
            if !services.contains(&service) {
                services.push(service);
            }
        }
        Ok(Self(services))
    }
}

/// What someone writes of a new page, without its place.
#[derive(Debug)]
pub(super) struct Draft {
    pub title: Title,
    pub body: PageBody,
    pub emoji: Option<Emoji>,
    pub kind: Kind,
    pub services: Services,
    /// Why it was made.
    pub note: Option<Note>,
}

/// Where a page is in its workspace.
#[derive(Debug)]
pub(super) struct Place {
    /// The id of its collection.
    pub collection: String,
    pub parent: Option<String>,
    /// Among the pages with the same parent, from 0.
    pub position: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_keeps_its_spaces_and_gets_one_kind_of_line_ending() {
        let body = body_of("  a \r\nb\rc\n\n").unwrap();
        assert_eq!(body.as_str(), "  a \nb\nc\n\n");
        assert_eq!(body_of("").unwrap().as_str(), "");
        // Counted after that, so that a page from Windows has as much room.
        assert!(body_of(&"\r\n".repeat(MAX_BODY)).is_ok());
        let error = body_of(&"x".repeat(MAX_BODY + 1)).unwrap_err();
        assert_eq!(error.title, "The body is too long");
    }

    #[test]
    fn services_are_keys_and_each_is_there_once() {
        let keys = |keys: &[&str]| keys.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>();
        let services = Services::parse(&keys(&["search", "checkout-api", "search"])).unwrap();
        assert_eq!(
            serde_json::json!(services),
            serde_json::json!(["search", "checkout-api"])
        );
        assert!(Services::parse(&keys(&["Not a key"])).is_err());
        assert!(Services::parse(&keys(&["a"; 20])).is_ok());
        let error = Services::parse(&keys(&["a"; 21])).unwrap_err();
        assert_eq!(error.fix, "Use at most 20 services");
    }

    #[test]
    fn a_kind_is_read_back_as_it_is_stored() {
        for kind in [Kind::Page, Kind::Runbook] {
            assert_eq!(Kind::try_from(kind.as_str().to_owned()), Ok(kind));
        }
        assert!(Kind::try_from("Page".to_owned()).is_err());
    }
}
