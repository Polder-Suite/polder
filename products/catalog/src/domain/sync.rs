//! What one source says, after it is checked.

use polder_core::domain::{Invalid, Key, Name};

use crate::domain::{
    item::{Description, Kind, Properties},
    relation::RelationType,
};

/// One item as a source sees it.
pub struct Seen {
    pub key: Key,
    /// What was asked, for an item that is new. It is looked up.
    pub workspace: Option<String>,
    pub name: Option<Name>,
    pub description: Option<Description>,
    /// What the source calls the owner. One that is no team is reported and not saved.
    pub asked_owner: Option<String>,
    /// Empty until [`Seen::set_owner`].
    pub owner: Option<Key>,
    pub kind: Option<Kind>,
    pub properties: Properties,
}

impl Seen {
    /// `unknown` are the asked owners that are no team.
    pub fn set_owner(&mut self, unknown: &[String]) -> Result<(), Invalid> {
        let owner = self.asked_owner.as_ref();
        self.owner = owner
            .filter(|owner| !unknown.contains(owner))
            .map(|owner| Key::parse("team", owner))
            .transpose()?;
        Ok(())
    }
}

/// A relation that a source saw. A `target` that is no item is reported and not saved.
pub struct Link {
    pub item: Key,
    pub kind: RelationType,
    pub target: String,
}

/// Sorts the items by key, and refuses one that is there twice.
pub fn in_order(what: &str, mut items: Vec<Seen>) -> Result<Vec<Seen>, Invalid> {
    items.sort_by(|a, b| a.key.cmp(&b.key));
    match items.windows(2).find(|pair| pair[0].key == pair[1].key) {
        Some(pair) => Err(Invalid::new(
            format!("The {what} {} is in the list twice", pair[0].key),
            format!("Send every {what} once"),
        )),
        None => Ok(items),
    }
}
