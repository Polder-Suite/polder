//! What is true of an item, whoever asks.

use std::fmt::{self, Display};

use polder_core::domain::{FreeText, Invalid, Key, Text};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Value, json};

use crate::{
    cycles::CycleId,
    history::Differences,
    projects::{ProjectKey, StatusId, StatusName},
};

pub(super) type Title = Text<200>;
pub(super) type Description = FreeText<50_000>;
/// What someone looks for.
pub(super) type Search = FreeText<200>;

const MAX_SERVICES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub(crate) enum Kind {
    Task,
    Bug,
    Story,
}

/// From most to least urgent, so that the order of the variants sorts.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, sqlx::Type,
)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub(crate) enum Priority {
    Urgent,
    High,
    Medium,
    Low,
}

/// The project and number of an item, such as `PAY-151`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ItemKey {
    pub project: ProjectKey,
    pub number: i32,
}

impl ItemKey {
    /// Splits `PAY-151` in `PAY` and 151. Only the exact form counts.
    pub fn parse(key: &str) -> Option<Self> {
        let (project, digits) = key.split_once('-')?;
        let number: i32 = digits.parse().ok()?;
        if number <= 0 || digits != number.to_string() {
            return None;
        }
        let project = ProjectKey::parse(project).ok()?;
        Some(Self { project, number })
    }
}

impl Display for ItemKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.project, self.number)
    }
}

impl Serialize for ItemKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// The key of someone who is known here. `store::find_person` looks them up. Their form is
/// not checked again, because a key that got a number can be longer than a new one may be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub(crate) struct PersonKey(String);

impl PersonKey {
    pub(super) fn known(key: String) -> Self {
        Self(key)
    }
}

/// What can be changed about an item.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(super) struct Fields {
    #[sqlx(rename = "type")]
    pub kind: Kind,
    pub title: Title,
    pub description: Option<Description>,
    pub priority: Priority,
    pub assignee: Option<PersonKey>,
    pub services: Vec<Key>,
    pub cycle: Option<CycleId>,
    #[sqlx(rename = "status_id")]
    pub status: StatusId,
    #[sqlx(rename = "status")]
    pub status_name: StatusName,
}

impl Fields {
    /// What is different from before. Everything that is filled in, for a new item.
    pub fn differences(&self, before: Option<&Self>) -> Differences {
        let mut differences = Differences::default();
        let old = before.map(Self::shown);
        for (index, (field, now)) in self.shown().into_iter().enumerate() {
            let old = old.as_ref().map_or(Value::Null, |old| old[index].1.clone());
            differences.note(field, old, now);
        }
        differences
    }

    /// As the history shows them.
    fn shown(&self) -> [(&'static str, Value); 8] {
        [
            ("type", json!(self.kind)),
            ("title", json!(self.title)),
            ("description", json!(self.description)),
            ("priority", json!(self.priority)),
            ("assignee", json!(self.assignee)),
            ("services", json!(self.services)),
            ("cycle", json!(self.cycle)),
            ("status", json!(self.status_name)),
        ]
    }
}

/// Without text is the same as leaving it out.
pub(super) fn description(text: Option<String>) -> Result<Option<Description>, Invalid> {
    let text = text
        .map(|text| Description::parse("description", text))
        .transpose()?;
    Ok(text.filter(|text| !text.as_str().is_empty()))
}

/// Keeps the keys that can be keys, once each, and warns about the others.
pub(super) fn services(
    asked: Vec<String>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Key>, Invalid> {
    if asked.len() > MAX_SERVICES {
        return Err(Invalid::new(
            "There are too many services",
            format!("Use at most {MAX_SERVICES} services"),
        ));
    }
    let mut services = Vec::new();
    for asked in asked {
        match Key::parse("service", &asked) {
            Ok(service) if services.contains(&service) => {}
            Ok(service) => services.push(service),
            Err(_) => {
                let shown: String = asked.chars().take(64).collect();
                warnings.push(format!(
                    "Left out the service {shown:?}: a key has 1 to 64 lowercase letters, \
                     digits, hyphens or underscores"
                ));
            }
        }
    }
    Ok(services)
}

/// For a field that can be changed but not cleared.
pub(super) fn not_null<T>(field: &str, value: Option<T>) -> Result<T, Invalid> {
    value.ok_or_else(|| {
        Invalid::new(
            format!("{field} cannot be empty"),
            format!("Send a {field}, or leave it out to keep the current one"),
        )
    })
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Edge {
    First,
    Last,
}

/// Where a card goes, as it is asked for. At most one of `after`, `before` and `position`.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Move {
    /// The id or name of a status. Left out keeps the current one.
    pub status: Option<String>,
    pub after: Option<String>,
    pub before: Option<String>,
    pub position: Option<Edge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place<'a> {
    After(&'a str),
    Before(&'a str),
    At(Edge),
}

impl Move {
    pub fn asks_something(&self) -> bool {
        self.status.is_some()
            || self.after.is_some()
            || self.before.is_some()
            || self.position.is_some()
    }

    /// Nothing for a move to another status that does not say where in it.
    pub fn place(&self) -> Result<Option<Place<'_>>, Invalid> {
        match (&self.after, &self.before, self.position) {
            (Some(key), None, None) => Ok(Some(Place::After(key))),
            (None, Some(key), None) => Ok(Some(Place::Before(key))),
            (None, None, Some(edge)) => Ok(Some(Place::At(edge))),
            (None, None, None) if self.status.is_some() => Ok(None),
            _ => Err(Invalid::new(
                "The move does not say clearly where to",
                "Send status, and at most one of after, before and position (first or last)",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_a_strict_form() {
        let key = ItemKey::parse("PAY-151").unwrap();
        assert_eq!((key.project.as_str(), key.number), ("PAY", 151));
        assert_eq!(key.to_string(), "PAY-151");
        assert_eq!(json!(key), "PAY-151");
        for key in [
            "PAY-0",
            "PAY-01",
            "PAY-+1",
            "PAY--1",
            "PAY",
            "pay-1",
            "PAY-9999999999",
        ] {
            assert_eq!(ItemKey::parse(key), None, "{key}");
        }
    }

    #[test]
    fn a_move_says_one_place() {
        let text = |value: &str| Some(value.to_owned());
        let after = Move {
            after: text("PAY-1"),
            ..Move::default()
        };
        assert_eq!(after.place(), Ok(Some(Place::After("PAY-1"))));
        let only_a_status = Move {
            status: text("Done"),
            ..Move::default()
        };
        assert_eq!(only_a_status.place(), Ok(None));
        assert!(Move::default().place().is_err());
        let two = Move {
            status: text("Done"),
            before: text("PAY-1"),
            position: Some(Edge::Last),
            ..Move::default()
        };
        assert!(two.place().is_err());
    }

    #[test]
    fn services_are_kept_once_and_wrong_ones_are_named() {
        let mut warnings = Vec::new();
        let asked = ["search", "Not A Key", "search"].map(str::to_owned);
        let kept = services(asked.into(), &mut warnings).unwrap();
        assert_eq!(kept, [Key::parse("service", "search").unwrap()]);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("Not A Key"));
        let many = vec!["search".to_owned(); MAX_SERVICES + 1];
        assert!(services(many, &mut warnings).is_err());
    }
}
