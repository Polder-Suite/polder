//! How a revision was made.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action<'a> {
    Created,
    Changed,
    /// With the id of the suggestion.
    SuggestionAccepted(&'a str),
    /// With the number of the revision that came back.
    Restored(i32),
    Archived,
    Unarchived,
}

impl<'a> Action<'a> {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Changed => "changed",
            Self::SuggestionAccepted(_) => "suggestion_accepted",
            Self::Restored(_) => "restored",
            Self::Archived => "archived",
            Self::Unarchived => "unarchived",
        }
    }

    pub fn suggestion(self) -> Option<&'a str> {
        match self {
            Self::SuggestionAccepted(id) => Some(id),
            _ => None,
        }
    }

    pub fn restored_from(self) -> Option<i32> {
        match self {
            Self::Restored(revision) => Some(revision),
            _ => None,
        }
    }
}
