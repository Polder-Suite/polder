//! Changing part of a text by finding and replacing. No database and no clock.

use polder_core::{
    domain::{FreeText, Invalid},
    error::ApiError,
};
use serde::{Deserialize, Serialize};

use super::domain::{MAX_BODY, PageBody};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Edit {
    /// Must occur exactly once. Empty only for a text that is empty.
    pub find: String,
    pub replace: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    EmptyFind,
    Missing,
    MoreThanOnce,
}

/// Which edit cannot be applied, counted from 0, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Failed {
    pub index: usize,
    pub refusal: Refusal,
}

/// The edits of one change, of which the number and the size are checked. Their line
/// endings are the same as those of a page.
#[derive(Debug)]
pub(crate) struct Edits(Vec<Edit>);

impl Edits {
    const MAX: usize = 50;

    pub fn parse(edits: Vec<Edit>) -> Result<Self, Invalid> {
        if edits.len() > Self::MAX {
            return Err(Invalid::new(
                "There are too many edits",
                format!("Send at most {} edits", Self::MAX),
            ));
        }
        let part = |what: &str, text: String| {
            FreeText::<MAX_BODY>::parse(what, text).map(|text| normalize(text.as_str()))
        };
        edits
            .into_iter()
            .map(|edit| {
                Ok(Edit {
                    find: part("find of an edit", edit.find)?,
                    replace: part("replace of an edit", edit.replace)?,
                })
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub fn as_slice(&self) -> &[Edit] {
        &self.0
    }
}

/// One kind of line ending, so that an edit from Windows finds its text.
pub(super) fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Applies the edits in order, each on the result of the one before. Gives the
/// whole new text, or the first edit that fails.
pub(crate) fn apply(text: &str, edits: &[Edit]) -> Result<String, Failed> {
    let mut text = text.to_owned();
    for (index, edit) in edits.iter().enumerate() {
        let start = find_once(&text, &edit.find).map_err(|refusal| Failed { index, refusal })?;
        text.replace_range(start..start + edit.find.len(), &edit.replace);
    }
    Ok(text)
}

fn find_once(text: &str, find: &str) -> Result<usize, Refusal> {
    let Some(first) = find.chars().next() else {
        return if text.is_empty() {
            Ok(0)
        } else {
            Err(Refusal::EmptyFind)
        };
    };
    let start = text.find(find).ok_or(Refusal::Missing)?;
    // From the next character on, so that "aa" is found twice in "aaa".
    if text[start + first.len_utf8()..].contains(find) {
        return Err(Refusal::MoreThanOnce);
    }
    Ok(start)
}

/// The new text, or an answer that says which edit failed and what to do.
pub(crate) fn apply_to_page(
    code: &'static str,
    page: &str,
    text: &PageBody,
    edits: &[Edit],
) -> Result<PageBody, ApiError> {
    let new = apply(text.as_str(), edits).map_err(|failed| refused(code, page, edits, failed))?;
    Ok(PageBody::parse("body", new)?)
}

fn refused(code: &'static str, page: &str, edits: &[Edit], failed: Failed) -> ApiError {
    let Failed { index, refusal } = failed;
    let which = format!("Edit {} of {} (edits[{index}])", index + 1, edits.len());
    let find = edits.get(index).map_or("", |edit| edit.find.as_str());
    let mut shown: String = find.chars().take(80).collect();
    if shown.len() < find.len() {
        shown.push('…');
    }
    let (title, fix) = match refusal {
        Refusal::EmptyFind => (
            format!("{which} has an empty find"),
            format!(
                "Give edits[{index}] a find. To add text, find what is next to it and repeat \
                 that in replace. Only an empty page takes an empty find."
            ),
        ),
        Refusal::Missing => (
            format!("{which} cannot be applied: its find {shown:?} is not in the text"),
            format!(
                "Read the page with GET /v1/pages/{page} and copy the find of edits[{index}] \
                 exactly as it is there, with its spaces, line breaks and Markdown marks. Edits \
                 are applied in order, so an earlier edit may have changed it. Nothing was saved."
            ),
        ),
        Refusal::MoreThanOnce => (
            format!("{which} cannot be applied: its find {shown:?} is in the text more than once"),
            format!(
                "Make the find of edits[{index}] longer, with the text around it, until it \
                 occurs once. Nothing was saved."
            ),
        ),
    };
    ApiError::conflict(code, title, fix)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(find: &str, replace: &str) -> Edit {
        Edit {
            find: find.to_owned(),
            replace: replace.to_owned(),
        }
    }

    fn failed(index: usize, refusal: Refusal) -> Result<String, Failed> {
        Err(Failed { index, refusal })
    }

    #[test]
    fn applies_in_order_on_the_result_so_far() {
        let edits = [edit("Platform", "Payments"), edit("Payments team", "Eva")];
        assert_eq!(
            apply("Page the Platform team", &edits),
            Ok("Page the Eva".to_owned())
        );
        assert_eq!(apply("same", &[]), Ok("same".to_owned()));
        assert_eq!(apply("één twee", &[edit("één ", "")]), Ok("twee".into()));
    }

    #[test]
    fn names_the_edit_that_fails() {
        let good = edit("one", "1");
        assert_eq!(
            apply("one two two", &[good.clone(), edit("two", "2")]),
            failed(1, Refusal::MoreThanOnce)
        );
        // The first edit already took it away.
        assert_eq!(
            apply("one two", &[good.clone(), good]),
            failed(1, Refusal::Missing)
        );
        assert_eq!(
            apply("One", &[edit("one", "")]),
            failed(0, Refusal::Missing)
        );
    }

    #[test]
    fn overlapping_places_count_as_more_than_one() {
        for (text, find) in [("aaa", "aa"), ("ééé", "éé"), ("a\n\n\nb", "\n\n")] {
            assert_eq!(
                apply(text, &[edit(find, "x")]),
                failed(0, Refusal::MoreThanOnce),
                "{text:?}"
            );
        }
    }

    #[test]
    fn an_empty_find_only_fills_an_empty_text() {
        assert_eq!(apply("", &[edit("", "Hello")]), Ok("Hello".to_owned()));
        assert_eq!(
            apply("Hello", &[edit("", "x")]),
            failed(0, Refusal::EmptyFind)
        );
    }

    #[test]
    fn replacement_text_is_taken_as_it_is() {
        assert_eq!(apply("a.b", &[edit(".", "$1\\n")]), Ok("a$1\\nb".into()));
    }

    #[test]
    fn line_endings_become_one_kind() {
        assert_eq!(normalize("a\r\nb\rc\n"), "a\nb\nc\n");
    }

    #[test]
    fn edits_have_a_most_and_one_kind_of_line_ending() {
        let edits = Edits::parse(vec![edit(" a\r\nb", "c\rd ")]).unwrap();
        assert_eq!(edits.as_slice(), [edit(" a\nb", "c\nd ")]);
        assert!(Edits::parse(vec![edit("a", "b"); 50]).is_ok());
        let error = Edits::parse(vec![edit("a", "b"); 51]).unwrap_err();
        assert_eq!(error.title, "There are too many edits");
        let error = Edits::parse(vec![edit("a", &"x".repeat(MAX_BODY + 1))]).unwrap_err();
        assert_eq!(error.title, "The replace of an edit is too long");
    }
}
