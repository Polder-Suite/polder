//! What is true of an alert, whoever asks.

use polder_core::domain::Invalid;
use serde::Serialize;
use serde_json::Value;

use crate::{policies::Step, severity::Severity};

/// Text of at most `MAX` characters that another system sent. It is never refused,
/// because that would lose an alert: what is too long is cut off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub(crate) struct Cut<const MAX: usize>(String);

pub(crate) type Service = Cut<200>;
pub(crate) type DedupKey = Cut<500>;
pub(crate) type Title = Cut<500>;
pub(crate) type Link = Cut<2000>;

impl<const MAX: usize> Cut<MAX> {
    /// Postgres cannot store the null character.
    pub fn from_outside(text: &str) -> Self {
        let text = text.replace('\0', "");
        Self(text.trim().chars().take(MAX).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Title {
    /// For an event that has none.
    pub fn of_service(service: &Service) -> Self {
        Self(format!("Alert for {}", service.0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Status {
    Triggered,
    Acknowledged,
    Resolved,
}

impl Status {
    const ALL: [Self; 3] = [Self::Triggered, Self::Acknowledged, Self::Resolved];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Triggered => "triggered",
            Self::Acknowledged => "acknowledged",
            Self::Resolved => "resolved",
        }
    }

    /// Those that a list is asked for: one, `open` or all of them.
    pub fn asked(status: Option<&str>) -> Result<Vec<Self>, Invalid> {
        match status {
            None => Ok(Self::ALL.to_vec()),
            Some("open") => Ok(vec![Self::Triggered, Self::Acknowledged]),
            Some(status) => Self::ALL
                .into_iter()
                .find(|known| known.as_str() == status)
                .map(|known| vec![known])
                .ok_or_else(|| {
                    Invalid::new(
                        format!("There is no status {status:?}"),
                        "Use open, triggered, acknowledged or resolved",
                    )
                }),
        }
    }
}

/// From the database.
impl TryFrom<String> for Status {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == text)
            .ok_or_else(|| format!("an alert has the unknown status {text:?}"))
    }
}

/// What the timeline of an alert can say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryKind {
    Triggered,
    PageQueued,
    NobodyOnCall,
    Acknowledged,
    Escalated,
    Resolved,
}

impl EntryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Triggered => "triggered",
            Self::PageQueued => "page_queued",
            Self::NobodyOnCall => "nobody_on_call",
            Self::Acknowledged => "acknowledged",
            Self::Escalated => "escalated",
            Self::Resolved => "resolved",
        }
    }
}

pub(crate) struct NewAlert<'a> {
    pub service: &'a Service,
    /// Without one the alert stays alone.
    pub dedup_key: Option<&'a DedupKey>,
    pub severity: Severity,
    pub title: &'a Title,
    pub details: &'a Value,
    pub links: &'a [Link],
    /// A copy, so that changing a policy does not affect an alert that is running.
    pub steps: Vec<Step>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_outside_is_cut_and_never_refused() {
        let cut = |text: &str| Cut::<5>::from_outside(text);
        assert_eq!(cut(" a\0b\n").as_str(), "ab");
        assert_eq!(cut("éééééé").as_str(), "ééééé");
        // The end of a long key stays as it always was, so that it finds its alert.
        assert_eq!(cut("abcd efgh").as_str(), "abcd ");
        assert!(cut(" \0 ").is_empty());
    }

    #[test]
    fn a_list_is_asked_by_status() {
        assert_eq!(Status::asked(None).unwrap().len(), 3);
        assert_eq!(
            Status::asked(Some("open")).unwrap(),
            [Status::Triggered, Status::Acknowledged]
        );
        assert_eq!(Status::asked(Some("resolved")).unwrap(), [Status::Resolved]);
        assert!(Status::asked(Some("Resolved")).is_err());
    }
}
