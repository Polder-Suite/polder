//! Changing part of a text by finding and replacing. No database and no clock.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    /// Must occur exactly once. Empty only for a text that is empty.
    pub find: String,
    pub replace: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    EmptyFind,
    Missing,
    MoreThanOnce,
}

/// Which edit cannot be applied, counted from 0, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failed {
    pub index: usize,
    pub refusal: Refusal,
}

/// One kind of line ending, so that an edit from Windows finds its text.
pub fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Applies the edits in order, each on the result of the one before. Gives the
/// whole new text, or the first edit that fails.
pub fn apply(text: &str, edits: &[Edit]) -> Result<String, Failed> {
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
}
