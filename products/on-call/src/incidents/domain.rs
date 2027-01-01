//! What is true of an incident, whoever asks.

use std::fmt::{self, Display};

use polder_core::domain::{Invalid, Text};
use serde::Serialize;

use crate::severity::Severity;

pub(super) type Title = Text<200>;
/// What changed, and why.
pub(super) type UpdateText = Text<10_000>;
pub(super) type FollowUpText = Text<500>;

/// Counts from 1 in the organisation. People and links call an incident `INC-{number}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(transparent)]
pub(super) struct Number(i32);

impl Number {
    /// Only the exact form that it is shown in.
    pub fn parse(key: &str) -> Option<Self> {
        let number = Self(key.strip_prefix("INC-")?.parse().ok()?);
        (number.0 > 0 && number.to_string() == key).then_some(number)
    }
}

impl Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "INC-{}", self.0)
    }
}

/// What someone declares.
#[derive(Debug)]
pub(super) struct Declaration {
    pub title: Title,
    pub severity: Severity,
    pub services: Services,
}

/// Each of them once, in the order they were named.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub(super) struct Services(Vec<String>);

impl Services {
    pub fn parse(services: &[String]) -> Result<Self, Invalid> {
        let mut found = Self(Vec::new());
        for service in services {
            found.add(Text::<200>::parse("service", service)?.into_string());
        }
        Ok(found)
    }

    /// The service of an alert is taken as it is, because its alert has it already.
    pub fn add(&mut self, service: String) {
        if !self.0.contains(&service) {
            self.0.push(service);
        }
    }

    pub fn as_slice(&self) -> &[String] {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Role {
    Lead,
    Investigator,
    Communication,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lead => "lead",
            Self::Investigator => "investigator",
            Self::Communication => "communication",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Lead, Self::Investigator, Self::Communication]
            .into_iter()
            .find(|role| role.as_str() == text)
    }
}

/// Who can read an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Audience {
    Internal,
    Public,
}

impl Audience {
    pub fn parse(text: Option<&str>) -> Result<Self, Invalid> {
        match text {
            None | Some("internal") => Ok(Self::Internal),
            Some("public") => Ok(Self::Public),
            Some(audience) => Err(Invalid::new(
                format!("There is no audience {audience:?}"),
                "Use internal or public",
            )),
        }
    }
}

/// What the timeline of an incident can say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EntryKind {
    Declared,
    Update,
    Role,
    FollowUp,
    FollowUpDone,
    FollowUpReopened,
}

impl EntryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Update => "update",
            Self::Role => "role",
            Self::FollowUp => "follow_up",
            Self::FollowUpDone => "follow_up_done",
            Self::FollowUpReopened => "follow_up_reopened",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Status {
    Investigating,
    Fixing,
    Monitoring,
    Resolved,
}

impl Status {
    pub const ALL: [Self; 4] = [
        Self::Investigating,
        Self::Fixing,
        Self::Monitoring,
        Self::Resolved,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Investigating => "investigating",
            Self::Fixing => "fixing",
            Self::Monitoring => "monitoring",
            Self::Resolved => "resolved",
        }
    }

    /// Those that a list is asked for: one, `open` or all of them.
    pub fn asked(status: Option<&str>) -> Result<Vec<Self>, Invalid> {
        match status {
            None => Ok(Self::ALL.to_vec()),
            Some("open") => Ok(vec![Self::Investigating, Self::Fixing, Self::Monitoring]),
            Some(status) => Self::parse(status).map(|known| vec![known]).ok_or_else(|| {
                Invalid::new(
                    format!("There is no status {status:?}"),
                    "Use open, investigating, fixing, monitoring or resolved",
                )
            }),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == text)
    }
}

/// A resolved incident takes no more status changes.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct AlreadyResolved;

/// What an update does to the status: the new one, or nothing when it stays.
/// Open incidents move freely, also back, because a fix can fail.
pub(super) fn change(
    current: Status,
    asked: Option<Status>,
) -> Result<Option<Status>, AlreadyResolved> {
    match asked {
        None => Ok(None),
        Some(_) if current == Status::Resolved => Err(AlreadyResolved),
        Some(status) => Ok((status != current).then_some(status)),
    }
}

/// From the database.
impl TryFrom<String> for Status {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        Self::parse(&text).ok_or_else(|| format!("an incident has the unknown status {text:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_incident_moves_both_ways() {
        use Status::{Fixing, Investigating, Monitoring, Resolved};
        assert_eq!(change(Investigating, Some(Fixing)), Ok(Some(Fixing)));
        assert_eq!(
            change(Monitoring, Some(Investigating)),
            Ok(Some(Investigating))
        );
        assert_eq!(change(Monitoring, Some(Resolved)), Ok(Some(Resolved)));
        assert_eq!(change(Fixing, Some(Fixing)), Ok(None));
        assert_eq!(change(Fixing, None), Ok(None));
    }

    #[test]
    fn a_resolved_incident_takes_no_status() {
        for status in Status::ALL {
            assert_eq!(change(Status::Resolved, Some(status)), Err(AlreadyResolved));
        }
        assert_eq!(change(Status::Resolved, None), Ok(None));
    }

    #[test]
    fn a_number_is_read_only_as_it_is_shown() {
        assert_eq!(Number::parse("INC-58").unwrap().to_string(), "INC-58");
        for key in [
            "58",
            "inc-58",
            "INC-058",
            "INC-+5",
            "INC-0",
            "INC--1",
            "INC-99999999999",
        ] {
            assert_eq!(Number::parse(key), None, "{key}");
        }
    }

    #[test]
    fn services_are_named_once() {
        let named = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        let mut services = Services::parse(&named(&["web", " api ", "web"])).unwrap();
        services.add("api".to_owned());
        services.add("search".to_owned());
        assert_eq!(services.as_slice(), named(&["web", "api", "search"]));
        assert!(Services::parse(&named(&[" "])).is_err());
        assert!(Services::parse(&named(&[&"x".repeat(201)])).is_err());
    }
}
