//! What someone should pick up now.

use serde::{Deserialize, Serialize};

use crate::status::Group;

/// From most to least urgent, so that the order of the variants sorts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Urgent,
    High,
    Medium,
    Low,
}

impl Priority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Urgent => "urgent",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub key: String,
    pub group: Group,
    pub priority: Priority,
    pub assignee: Option<String>,
    pub in_active_cycle: bool,
    /// Lower is older.
    pub age: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Theirs, and already being worked on.
    InProgress,
    /// Theirs, and not started.
    Assigned,
    /// Nobody's, not started, in a running cycle.
    UnassignedInCycle,
}

/// The items `person` can pick up, the best first. Within one reason the order
/// is priority, then the running cycle, then age.
pub fn pick<'a>(person: &str, candidates: &'a [Candidate]) -> Vec<(&'a Candidate, Why)> {
    let mut found: Vec<(&Candidate, Why)> = candidates
        .iter()
        .filter_map(|item| {
            let mine = item.assignee.as_deref() == Some(person);
            let why = match item.group {
                Group::Doing if mine => Why::InProgress,
                Group::Todo if mine => Why::Assigned,
                Group::Todo if item.assignee.is_none() && item.in_active_cycle => {
                    Why::UnassignedInCycle
                }
                _ => return None,
            };
            Some((item, why))
        })
        .collect();
    found.sort_by_key(|(item, why)| (*why, item.priority, !item.in_active_cycle, item.age));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(
        key: &str,
        group: Group,
        priority: Priority,
        assignee: Option<&str>,
        in_active_cycle: bool,
        age: i64,
    ) -> Candidate {
        Candidate {
            key: key.to_owned(),
            group,
            priority,
            assignee: assignee.map(str::to_owned),
            in_active_cycle,
            age,
        }
    }

    fn keys<'a>(found: &[(&'a Candidate, Why)]) -> Vec<&'a str> {
        found.iter().map(|(item, _)| item.key.as_str()).collect()
    }

    #[test]
    fn started_work_comes_first_then_assigned_then_free_in_the_cycle() {
        use Group::{Doing, Todo};
        use Priority::{High, Low, Urgent};
        let all = [
            item("free", Todo, Urgent, None, true, 1),
            item("assigned-low", Todo, Low, Some("noor"), false, 2),
            item("assigned-high", Todo, High, Some("noor"), false, 3),
            item("doing", Doing, Low, Some("noor"), false, 4),
        ];
        assert_eq!(
            keys(&pick("noor", &all)),
            ["doing", "assigned-high", "assigned-low", "free"]
        );
    }

    #[test]
    fn equal_priority_goes_to_the_cycle_and_then_the_oldest() {
        use Group::Todo;
        use Priority::Medium;
        let all = [
            item("new", Todo, Medium, Some("noor"), false, 3),
            item("old", Todo, Medium, Some("noor"), false, 1),
            item("cycle", Todo, Medium, Some("noor"), true, 2),
        ];
        assert_eq!(keys(&pick("noor", &all)), ["cycle", "old", "new"]);
    }

    #[test]
    fn leaves_out_what_is_not_theirs_to_take() {
        use Group::{Doing, Done, Todo};
        use Priority::Urgent;
        let all = [
            item("others", Todo, Urgent, Some("eva"), true, 1),
            item("done", Done, Urgent, Some("noor"), true, 2),
            item("outside-cycle", Todo, Urgent, None, false, 3),
            item("unowned-doing", Doing, Urgent, None, true, 4),
        ];
        assert!(pick("noor", &all).is_empty());
    }
}
