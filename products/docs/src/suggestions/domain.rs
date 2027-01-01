//! What can happen to a suggestion.

use polder_core::domain::Invalid;
use serde::{Deserialize, Serialize};

use crate::shared::Note;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Stage {
    Open,
    Accepted,
    Rejected,
}

impl Stage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
        }
    }
}

/// From the database.
impl TryFrom<String> for Stage {
    type Error = Invalid;

    fn try_from(stage: String) -> Result<Self, Invalid> {
        [Self::Open, Self::Accepted, Self::Rejected]
            .into_iter()
            .find(|known| known.as_str() == stage)
            .ok_or_else(|| {
                Invalid::new(
                    format!("{stage:?} is not a state"),
                    "Use open, accepted or rejected",
                )
            })
    }
}

/// How a suggestion stops being open. Only an accepted one has made a revision.
#[derive(Debug)]
pub(super) enum Decision {
    /// With the revision that it made.
    Accepted(i32),
    /// With why.
    Rejected(Option<Note>),
}

impl Decision {
    pub fn stage(&self) -> Stage {
        match self {
            Self::Accepted(_) => Stage::Accepted,
            Self::Rejected(_) => Stage::Rejected,
        }
    }

    pub fn revision(&self) -> Option<i32> {
        match self {
            Self::Accepted(revision) => Some(*revision),
            Self::Rejected(_) => None,
        }
    }

    pub fn note(&self) -> Option<&Note> {
        match self {
            Self::Accepted(_) => None,
            Self::Rejected(note) => note.as_ref(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_is_read_back_as_it_is_stored() {
        for stage in [Stage::Open, Stage::Accepted, Stage::Rejected] {
            assert_eq!(Stage::try_from(stage.as_str().to_owned()), Ok(stage));
        }
        assert!(Stage::try_from("closed".to_owned()).is_err());
    }
}
