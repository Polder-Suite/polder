//! The rules for project keys and statuses.

use serde::{Deserialize, Serialize};

pub const MAX_STATUSES: usize = 30;
const MAX_NAME: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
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
pub const DEFAULTS: [(&str, Group); 4] = [
    ("To do", Group::Todo),
    ("In progress", Group::Doing),
    ("In review", Group::Doing),
    ("Done", Group::Done),
];

/// 2 to 10 capitals and digits, starting with a letter.
pub fn is_project_key(key: &str) -> bool {
    (2..=10).contains(&key.len())
        && key.starts_with(|c: char| c.is_ascii_uppercase())
        && key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Splits `PAY-151` in `PAY` and 151. Only the exact form counts.
pub fn parse_item_key(key: &str) -> Option<(&str, i32)> {
    let (project, digits) = key.split_once('-')?;
    let number: i32 = digits.parse().ok()?;
    (is_project_key(project) && number > 0 && digits == number.to_string())
        .then_some((project, number))
}

pub struct Existing {
    pub id: String,
    pub name: String,
    pub has_items: bool,
}

/// A status as it is asked for. Without an id it is a new one.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    pub id: Option<String>,
    pub name: String,
    pub group: Group,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Planned {
    /// Empty for a new status.
    pub id: Option<String>,
    pub name: String,
    pub group: Group,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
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
pub struct Plan {
    /// In the order they are asked for.
    pub statuses: Vec<Planned>,
    pub removed: Vec<String>,
}

/// What to do to get from the current statuses to the wanted ones.
///
/// An entry with an id is that status, so another name renames it. An entry
/// without an id is a current status with that name, if no entry claims it by
/// id, and otherwise a new one.
pub fn plan(existing: &[Existing], wanted: &[Wanted]) -> Result<Plan, Refusal> {
    if wanted.len() > MAX_STATUSES {
        return Err(Refusal::TooMany);
    }
    let mut claimed: Vec<&str> = Vec::new();
    for id in wanted.iter().filter_map(|status| status.id.as_deref()) {
        if !existing.iter().any(|status| status.id == id) {
            return Err(Refusal::UnknownId(id.to_owned()));
        }
        if claimed.contains(&id) {
            return Err(Refusal::DoubleId(id.to_owned()));
        }
        claimed.push(id);
    }
    let mut names: Vec<String> = Vec::new();
    let mut statuses = Vec::new();
    for status in wanted {
        let name = status.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(Refusal::BadName(status.name.clone()));
        }
        let lower = name.to_lowercase();
        if names.contains(&lower) {
            return Err(Refusal::DoubleName(name.to_owned()));
        }
        let id = status.id.clone().or_else(|| {
            existing
                .iter()
                .find(|old| old.name.to_lowercase() == lower && !claimed.contains(&old.id.as_str()))
                .map(|old| old.id.clone())
        });
        names.push(lower);
        statuses.push(Planned {
            id,
            name: name.to_owned(),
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
                .any(|status| status.id.as_deref() == Some(old.id.as_str()))
        })
        .collect();
    let in_use: Vec<String> = removed
        .iter()
        .filter(|old| old.has_items)
        .map(|old| old.name.clone())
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
            id: id.to_owned(),
            name: name.to_owned(),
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
            assert!(is_project_key(key), "{key}");
        }
        for key in ["P", "pay", "2PAY", "PA-Y", "ABCDEFGHIJK", "", "PÄY"] {
            assert!(!is_project_key(key), "{key}");
        }
        assert_eq!(parse_item_key("PAY-151"), Some(("PAY", 151)));
        for key in [
            "PAY-0",
            "PAY-01",
            "PAY-+1",
            "PAY--1",
            "PAY",
            "pay-1",
            "PAY-9999999999",
        ] {
            assert_eq!(parse_item_key(key), None, "{key}");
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
        let ids: Vec<Option<&str>> = plan.statuses.iter().map(|s| s.id.as_deref()).collect();
        assert_eq!(ids, [Some("a"), Some("b"), None]);
        assert_eq!(plan.removed, ["c"]);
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
        assert_eq!(plan.statuses[1].id.as_deref(), Some("b"));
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
