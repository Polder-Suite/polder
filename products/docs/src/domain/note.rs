//! Why something changed.

use polder_core::{domain::Text, error::ApiError};

pub(crate) type Note = Text<500>;

/// Only spaces is the same as leaving it out.
pub(crate) fn note_of(note: Option<&str>) -> Result<Option<Note>, ApiError> {
    Ok(Note::parse_optional("note", note)?)
}
