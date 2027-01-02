//! The rules for project keys and statuses.

use std::fmt::{self, Display};

use polder_core::domain::{Invalid, Text};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_STATUSES: usize = 30;

/// Like `polder_core::domain::Name`, which words its errors in another way.
pub(crate) type ProjectName = Text<100>;

pub(crate) type StatusName = Text<50>;

/// 2 to 10 capitals and digits, starting with a letter, such as `PAY`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub(crate) struct ProjectKey(String);

impl ProjectKey {
    pub fn parse(key: &str) -> Result<Self, Invalid> {
        let valid = (2..=10).contains(&key.len())
            && key.starts_with(|c: char| c.is_ascii_uppercase())
            && key
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
        if valid {
            Ok(Self(key.to_owned()))
        } else {
            Err(Invalid::new(
                format!("{key:?} is not a valid key for a project"),
                "Use 2 to 10 capitals and digits, starting with a letter, for example PAY",
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Display for ProjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The id of a status that exists. Only the database gives one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub(crate) struct StatusId(String);

impl StatusId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub(crate) enum Group {
    Todo,
    Doing,
    Done,
}

impl Group {
    pub const ALL: [Self; 3] = [Self::Todo, Self::Doing, Self::Done];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Doing => "doing",
            Self::Done => "done",
        }
    }
}

/// The statuses of a new project.
pub(crate) const DEFAULTS: [(&str, Group); 4] = [
    ("To do", Group::Todo),
    ("In progress", Group::Doing),
    ("In review", Group::Doing),
    ("Done", Group::Done),
];

pub(crate) struct Existing {
    pub id: StatusId,
    pub name: StatusName,
    pub has_items: bool,
}

/// A status as it is asked for. Without an id it is a new one.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Wanted {
    pub id: Option<String>,
    pub name: String,
    pub group: Group,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Planned {
    /// Empty for a new status.
    pub id: Option<StatusId>,
    pub name: StatusName,
    pub group: Group,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    TooMany,
    BadName(String),
    DoubleName(String),
    UnknownId(String),
    DoubleId(String),
    NoStatusIn(Group),
    /// The names of removed statuses that still have items.
    InUse(Vec<String>),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    /// In the order they are asked for.
    pub statuses: Vec<Planned>,
    pub removed: Vec<StatusId>,
}

/// What to do to get from the current statuses to the wanted ones.
///
/// An entry with an id is that status, so another name renames it. An entry
/// without an id is a current status with that name, if no entry claims it by
/// id, and otherwise a new one.
pub(crate) fn plan(existing: &[Existing], wanted: &[Wanted]) -> Result<Plan, Refusal> {
    if wanted.len() > MAX_STATUSES {
        return Err(Refusal::TooMany);
    }
    let with_id = |id: &str| existing.iter().find(|status| status.id.as_str() == id);
    let mut claimed: Vec<&StatusId> = Vec::new();
    for id in wanted.iter().filter_map(|status| status.id.as_deref()) {
        let Some(status) = with_id(id) else {
            return Err(Refusal::UnknownId(id.to_owned()));
        };
        if claimed.contains(&&status.id) {
            return Err(Refusal::DoubleId(id.to_owned()));
        }
        claimed.push(&status.id);
    }
    let mut names: Vec<String> = Vec::new();
    let mut statuses = Vec::new();
    for status in wanted {
        let name = StatusName::parse("name", &status.name)
            .map_err(|_| Refusal::BadName(status.name.clone()))?;
        let lower = name.as_str().to_lowercase();
        if names.contains(&lower) {
            return Err(Refusal::DoubleName(name.into_string()));
        }
        let old = match &status.id {
            Some(id) => with_id(id),
            None => existing.iter().find(|old| {
                old.name.as_str().to_lowercase() == lower && !claimed.contains(&&old.id)
            }),
        };
        names.push(lower);
        statuses.push(Planned {
            id: old.map(|old| old.id.clone()),
            name,
            group: status.group,
        });
    }
    if let Some(group) = Group::ALL
        .into_iter()
        .find(|group| !statuses.iter().any(|status| status.group == *group))
    {
        return Err(Refusal::NoStatusIn(group));
    }
    let removed: Vec<&Existing> = existing
        .iter()
        .filter(|old| {
            !statuses
                .iter()
                .any(|status| status.id.as_ref() == Some(&old.id))
        })
        .collect();
    let in_use: Vec<String> = removed
        .iter()
        .filter(|old| old.has_items)
        .map(|old| old.name.to_string())
        .collect();
    if !in_use.is_empty() {
        return Err(Refusal::InUse(in_use));
    }
    Ok(Plan {
        statuses,
        removed: removed.iter().map(|old| old.id.clone()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn existing() -> Vec<Existing> {
        [
            ("a", "To do", true),
            ("b", "Doing", false),
            ("c", "Done", false),
        ]
        .map(|(id, name, has_items)| Existing {
            id: StatusId(id.to_owned()),
            name: StatusName::parse("name", name).unwrap(),
            has_items,
        })
        .into()
    }

    fn wanted(id: Option<&str>, name: &str, group: Group) -> Wanted {
        Wanted {
            id: id.map(str::to_owned),
            name: name.to_owned(),
            group,
        }
    }

    #[test]
    fn keys_have_a_strict_form() {
        for key in ["PA", "PAY", "P2", "ABCDEFGHIJ"] {
            assert_eq!(ProjectKey::parse(key).unwrap().as_str(), key);
        }
        for key in ["P", "pay", "2PAY", "PA-Y", "ABCDEFGHIJK", "", "PÄY"] {
            assert!(ProjectKey::parse(key).is_err(), "{key}");
        }
    }

    #[test]
    fn a_rename_keeps_the_status_and_a_new_name_without_id_is_new() {
        let plan = plan(
            &existing(),
            &[
                wanted(Some("a"), "Backlog", Group::Todo),
                wanted(None, "doing", Group::Doing),
                wanted(None, "Shipped", Group::Done),
            ],
        )
        .unwrap();
        let ids: Vec<Option<&str>> = plan
            .statuses
            .iter()
            .map(|status| status.id.as_ref().map(StatusId::as_str))
            .collect();
        assert_eq!(ids, [Some("a"), Some("b"), None]);
        assert_eq!(plan.removed, [StatusId("c".to_owned())]);
    }

    #[test]
    fn a_name_that_was_renamed_away_is_free_for_a_new_status() {
        let plan = plan(
            &existing(),
            &[
                wanted(None, "Doing", Group::Doing),
                wanted(Some("b"), "Review", Group::Doing),
                wanted(Some("a"), "To do", Group::Todo),
                wanted(Some("c"), "Done", Group::Done),
            ],
        )
        .unwrap();
        assert_eq!(plan.statuses[0].id, None);
        assert_eq!(plan.statuses[1].id, Some(StatusId("b".to_owned())));
    }

    #[test]
    fn mistakes_are_refused() {
        let base = || {
            vec![
                wanted(Some("a"), "To do", Group::Todo),
                wanted(Some("b"), "Doing", Group::Doing),
                wanted(Some("c"), "Done", Group::Done),
            ]
        };
        let with = |extra: Wanted| {
            let mut all = base();
            all.push(extra);
            plan(&existing(), &all).unwrap_err()
        };
        assert_eq!(
            with(wanted(None, " to DO ", Group::Todo)),
            Refusal::DoubleName("to DO".to_owned())
        );
        assert_eq!(
            with(wanted(Some("z"), "Z", Group::Todo)),
            Refusal::UnknownId("z".to_owned())
        );
        assert_eq!(
            with(wanted(Some("a"), "Z", Group::Todo)),
            Refusal::DoubleId("a".to_owned())
        );
        assert_eq!(
            with(wanted(None, "  ", Group::Todo)),
            Refusal::BadName("  ".to_owned())
        );
        assert_eq!(
            plan(&existing(), &base()[..2]).unwrap_err(),
            Refusal::NoStatusIn(Group::Done)
        );
        // "To do" has items, so it cannot go.
        let mut rest = base();
        rest[0] = wanted(None, "Ready", Group::Todo);
        assert_eq!(
            plan(&existing(), &rest).unwrap_err(),
            Refusal::InUse(vec!["To do".to_owned()])
        );
    }
}
