//! Splits a page into passages, one per heading, and names them with an anchor.
//! No database and no clock. Changing how this splits needs the table `passages`
//! to be filled again, and changing an anchor breaks links that people saved.

use std::collections::{HashMap, HashSet};

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::Serialize;

const MAX_ANCHOR: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    /// `None` for the text before the first heading.
    pub heading: Option<Heading>,
    /// The headings it falls under, from the outside in, without its own.
    pub under: Vec<String>,
    /// Without Markdown marks. The heading is not in it.
    pub text: String,
    /// Where it starts in the Markdown.
    start: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub text: String,
    /// 1 to 6.
    pub level: u8,
    pub anchor: String,
}

/// A heading that a link can point to.
#[derive(Serialize)]
pub struct Section {
    pub heading: String,
    pub level: u8,
    pub anchor: String,
}

/// The headings of a page, with the anchors that search and the screens use.
pub fn outline(markdown: &str) -> Vec<Section> {
    sections(&split(markdown))
}

pub fn sections(passages: &[Passage]) -> Vec<Section> {
    passages
        .iter()
        .filter_map(|passage| passage.heading.clone())
        .map(|heading| Section {
            heading: heading.text,
            level: heading.level,
            anchor: heading.anchor,
        })
        .collect()
}

/// There is always at least one passage, also for an empty page. A heading in a
/// list or quote does not start a passage, and a `#` in code is not a heading.
pub fn split(markdown: &str) -> Vec<Passage> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut passages = vec![Passage {
        heading: None,
        under: Vec::new(),
        text: String::new(),
        start: 0,
    }];
    let mut anchors = Anchors::default();
    // The headings that the next one can fall under, from the outside in.
    let mut above: Vec<(u8, String)> = Vec::new();
    // How many blocks and marks are open around the current place.
    let mut depth = 0usize;
    let mut open_heading: Option<(u8, usize, String)> = None;
    let mut html: Option<String> = None;
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        let mut add = |text: &str| match (&mut html, &mut open_heading) {
            (Some(html), _) => html.push_str(text),
            (None, Some((_, _, heading))) => heading.push_str(text),
            (None, None) => {
                if let Some(passage) = passages.last_mut() {
                    passage.text.push_str(text);
                }
            }
        };
        match event {
            Event::Start(tag) => {
                match tag {
                    Tag::Heading { level, .. } if depth == 0 => {
                        open_heading = Some((level as u8, range.start, String::new()));
                    }
                    Tag::HtmlBlock => html = Some(String::new()),
                    _ => {}
                }
                depth += 1;
            }
            Event::End(tag) => {
                depth = depth.saturating_sub(1);
                match tag {
                    TagEnd::Heading(_) if depth == 0 => {
                        if let Some((level, start, text)) = open_heading.take() {
                            let text = one_line(&text);
                            while above.last().is_some_and(|(other, _)| *other >= level) {
                                above.pop();
                            }
                            let under = above.iter().map(|(_, text)| text.clone()).collect();
                            above.push((level, text.clone()));
                            passages.push(Passage {
                                heading: Some(Heading {
                                    anchor: anchors.next(&text),
                                    text,
                                    level,
                                }),
                                under,
                                text: String::new(),
                                start,
                            });
                        }
                    }
                    TagEnd::HtmlBlock => {
                        let block = html.take().unwrap_or_default();
                        if let Some(passage) = passages.last_mut() {
                            passage.text.push_str(&without_tags(&block));
                            passage.text.push('\n');
                        }
                    }
                    TagEnd::Emphasis
                    | TagEnd::Strong
                    | TagEnd::Strikethrough
                    | TagEnd::Link
                    | TagEnd::Image => {}
                    _ => add("\n"),
                }
            }
            Event::Text(text) | Event::Code(text) | Event::Html(text) => add(&text),
            Event::SoftBreak | Event::HardBreak | Event::Rule => add("\n"),
            _ => {}
        }
    }
    for passage in &mut passages {
        passage.text = one_line(&passage.text);
    }
    if passages.len() > 1 && passages[0].text.is_empty() {
        passages.remove(0);
    }
    passages
}

/// The Markdown of one section: its heading, its text and everything under it.
pub fn section<'a>(markdown: &'a str, passages: &[Passage], anchor: &str) -> Option<&'a str> {
    let level_of = |passage: &Passage| passage.heading.as_ref().map(|heading| heading.level);
    let index = passages.iter().position(|passage| {
        passage
            .heading
            .as_ref()
            .is_some_and(|heading| heading.anchor == anchor)
    })?;
    let level = level_of(&passages[index])?;
    let end = passages[index + 1..]
        .iter()
        .find(|passage| level_of(passage).is_some_and(|other| other <= level))
        .map_or(markdown.len(), |passage| passage.start);
    markdown.get(passages[index].start..end)
}

/// Splits what belongs together with a dot, slash, hyphen or such into words, so
/// that `deploy` finds `deploy.sh` and `/v1/deploy`. Used for pages and for
/// questions. A mark at the start of a word stays: it can mean "without this".
pub fn searchable(text: &str) -> String {
    let mut after_word = false;
    text.chars()
        .map(|c| {
            let joins = after_word && matches!(c, '/' | '.' | '_' | ':' | '@' | '-');
            after_word = c.is_alphanumeric();
            if joins || c == '/' { ' ' } else { c }
        })
        .collect()
}

/// Like the anchors that people know from other Markdown sites: `Roll back` is
/// `roll-back`, and a second one is `roll-back-1`.
#[derive(Default)]
struct Anchors {
    used: HashSet<String>,
    next_number: HashMap<String, usize>,
}

impl Anchors {
    fn next(&mut self, heading: &str) -> String {
        let mut base: String = heading
            .to_lowercase()
            .chars()
            .filter_map(|c| match c {
                c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
                c if c.is_whitespace() => Some('-'),
                _ => None,
            })
            .take(MAX_ANCHOR)
            .collect();
        if base.is_empty() {
            base = "section".to_owned();
        }
        let mut anchor = base.clone();
        let number = self.next_number.entry(base.clone()).or_default();
        while !self.used.insert(anchor.clone()) {
            *number += 1;
            anchor = format!("{base}-{number}");
        }
        anchor
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Only for searching and excerpts. This does not make HTML safe to show.
fn without_tags(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        text.push(' ');
        rest = &rest[start..];
        let end = if rest.starts_with("<!--") { "-->" } else { ">" };
        match rest.find(end) {
            Some(at) => rest = &rest[at + end.len()..],
            None => return text,
        }
    }
    text.push_str(rest);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchors(markdown: &str) -> Vec<String> {
        split(markdown)
            .into_iter()
            .filter_map(|passage| passage.heading)
            .map(|heading| heading.anchor)
            .collect()
    }

    fn texts(markdown: &str) -> Vec<String> {
        split(markdown).into_iter().map(|p| p.text).collect()
    }

    #[test]
    fn one_passage_per_heading_with_the_text_before_it() {
        let found = split("Intro\n\n# Checkout\n\nIt pays.\n\nRoll back\n---\n\nRun it.\n");
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].heading, None);
        assert_eq!(found[0].text, "Intro");
        let heading = found[2].heading.as_ref().unwrap();
        assert_eq!(
            (
                heading.text.as_str(),
                heading.level,
                heading.anchor.as_str()
            ),
            ("Roll back", 2, "roll-back")
        );
        assert_eq!(found[2].under, ["Checkout"]);
        assert_eq!(found[2].text, "Run it.");
    }

    #[test]
    fn an_empty_page_still_has_a_passage() {
        for markdown in ["", "\n\n", "Just text"] {
            let found = split(markdown);
            assert_eq!(found.len(), 1, "{markdown:?}");
            assert_eq!(found[0].heading, None);
        }
        // Nothing before the heading means no passage for it.
        assert_eq!(split("# One").len(), 1);
    }

    #[test]
    fn a_hash_in_code_is_not_a_heading() {
        for markdown in [
            "# One\n\n```sh\n# not this\nls\n```\n\n## Two",
            "# One\n\n~~~\n# not this\n```\n# or this\n~~~\n\n## Two",
            "# One\n\n````\n```\n# not this\n```\n# or this\n````\n\n## Two",
            "# One\n\n    # not this\n\n## Two",
            "# One\n\n<pre>\n# not this\n</pre>\n\n## Two",
            "# One\n\n> # not this\n\n- # or this\n\n## Two",
            "# One\n\n#not this\n\n## Two",
        ] {
            assert_eq!(anchors(markdown), ["one", "two"], "{markdown}");
        }
        // A fence that is never closed runs to the end.
        assert_eq!(anchors("# One\n\n```\n# not this"), ["one"]);
        assert!(texts("# One\n\n```sh\n# not this\n```")[0].contains("# not this"));
    }

    #[test]
    fn anchors_are_readable_and_unique() {
        assert_eq!(
            anchors("# Step 1: Roll back!\n# `deploy.sh`\n# Café & bar\n# !!!\n# ???"),
            [
                "step-1-roll-back",
                "deploysh",
                "café--bar",
                "section",
                "section-1"
            ]
        );
        assert_eq!(
            anchors("# Foo\n# Foo\n# Foo-1\n# Foo"),
            ["foo", "foo-1", "foo-1-1", "foo-2"]
        );
        let long = format!("# {}", "a".repeat(500));
        assert_eq!(anchors(&long)[0].len(), MAX_ANCHOR);
    }

    #[test]
    fn text_has_no_markdown_marks() {
        let markdown = "Some **bold**, `code` and [a link](https://x.example \"t\").\n\
                        Next line\n\n- [ ] one\n- two\n\n| a | b |\n|---|---|\n| c | d |\n\n\
                        <details>\n<!-- a\nnote -->\nInside\n</details>\n\n![alt](x.png)";
        assert_eq!(
            texts(markdown),
            ["Some bold, code and a link. Next line one two a b c d Inside alt"]
        );
    }

    #[test]
    fn headings_know_what_they_fall_under() {
        let found = split("## A\n#### B\n### C\n# D\n## E");
        let under: Vec<Vec<String>> = found.into_iter().map(|p| p.under).collect();
        let expected: [&[&str]; 5] = [&[], &["A"], &["A"], &[], &["D"]];
        assert_eq!(under, expected);
    }

    #[test]
    fn a_section_holds_what_is_under_it() {
        let markdown = "Intro\n\n# A\na\n\n## B\nb\n\n```\n# x\n```\n\n### C\nc\n\n## D\nd\n";
        let passages = split(markdown);
        let get = |anchor| section(markdown, &passages, anchor);
        assert_eq!(get("b"), Some("## B\nb\n\n```\n# x\n```\n\n### C\nc\n\n"));
        assert_eq!(get("d"), Some("## D\nd\n"));
        assert_eq!(get("a"), markdown.strip_prefix("Intro\n\n"));
        assert_eq!(get("x"), None);
    }

    #[test]
    fn joined_words_can_be_found_apart() {
        assert_eq!(
            searchable("run deploy.sh on checkout-api via /v1/x"),
            "run deploy sh on checkout api via  v1 x"
        );
        // Without a word before it, a hyphen keeps its meaning.
        assert_eq!(searchable("deploy -secret"), "deploy -secret");
    }
}
