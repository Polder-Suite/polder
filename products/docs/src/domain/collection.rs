//! What a collection is called.

use polder_core::domain::{Invalid, Text};

/// Of another type than `Name`, because its errors say whether it is empty or too long.
pub(crate) type CollectionName = Text<100>;

pub(crate) fn name_of(name: &str) -> Result<CollectionName, Invalid> {
    CollectionName::parse("name", name)
}

/// The name of the collection that a workspace gets with its first page.
pub(crate) fn first() -> Result<CollectionName, Invalid> {
    name_of("General")
}
