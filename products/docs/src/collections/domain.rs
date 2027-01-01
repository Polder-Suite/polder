//! What a collection is called.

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
