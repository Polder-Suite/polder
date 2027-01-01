//! What a collection is called, and which one goes with another.

use polder_core::domain::{Invalid, Text};
use serde::Serialize;

/// Of another type than `Name`, because its errors say whether it is empty or too long.
pub(super) type CollectionName = Text<100>;

pub(super) fn name_of(name: &str) -> Result<CollectionName, Invalid> {
    CollectionName::parse("name", name)
}

/// The name of the collection that a workspace gets with its first page.
pub(super) fn first() -> Result<CollectionName, Invalid> {
    name_of("General")
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct Collection {
    pub id: String,
    #[serde(skip)]
    pub workspace_id: String,
    /// The key of its workspace.
    pub workspace: String,
    pub name: CollectionName,
}

/// The one with this name, however it is capitalised, or else the first.
pub(super) fn same_or_first<'a>(
    name: &CollectionName,
    others: &'a [Collection],
) -> Option<&'a Collection> {
    let name = name.as_str().to_lowercase();
    others
        .iter()
        .find(|one| one.name.as_str().to_lowercase() == name)
        .or(others.first())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collection(id: &str, name: &str) -> Collection {
        Collection {
            id: id.to_owned(),
            workspace_id: "wsk_1".to_owned(),
            workspace: "general".to_owned(),
            name: name_of(name).unwrap(),
        }
    }

    #[test]
    fn the_counterpart_has_the_same_name_or_is_the_first() {
        let there = [collection("col_1", "General"), collection("col_2", "ops")];
        let goes_to = |name: &str| {
            same_or_first(&name_of(name).unwrap(), &there).map(|found| found.id.as_str())
        };
        assert_eq!(goes_to("Ops"), Some("col_2"));
        assert_eq!(goes_to("Design"), Some("col_1"));
        assert!(same_or_first(&first().unwrap(), &[]).is_none());
    }
}
