//! How the pages of a workspace hang together. No database and no clock.

use std::collections::HashMap;

use polder_core::error::ApiError;
use serde::Serialize;

/// How many pages deep a tree can go.
pub const MAX_DEPTH: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    UnknownParent,
    /// The parent is the page itself or is under it.
    Cycle,
    TooDeep,
}

impl Refusal {
    /// What the one who asked for `parent` is told.
    pub fn error(self, parent: &str) -> ApiError {
        match self {
            Self::UnknownParent => unknown_parent(parent),
            Self::Cycle => ApiError::conflict(
                "page_under_itself",
                format!("{parent} is this page, or is somewhere under it"),
                "Choose a parent outside of this page, or move that one away first",
            ),
            Self::TooDeep => ApiError::conflict(
                "tree_too_deep",
                format!("That goes more than {MAX_DEPTH} pages deep"),
                "Choose a parent that is higher in the tree",
            ),
        }
    }
}

pub fn unknown_parent(parent: &str) -> ApiError {
    ApiError::invalid(
        format!("The collection has no page {parent} to put this under"),
        "Use a page from GET /v1/tree. A parent is in the same collection and is not archived.",
    )
}

/// May `page` go under `parent`? `parents` has every page of the workspace with its
/// parent. A new page is `None`.
pub fn check_parent(
    parents: &HashMap<String, Option<String>>,
    page: Option<&str>,
    parent: &str,
) -> Result<(), Refusal> {
    if !parents.contains_key(parent) {
        return Err(Refusal::UnknownParent);
    }
    let above = line(parents, parent);
    let Some(page) = page else {
        return if above.len() < MAX_DEPTH {
            Ok(())
        } else {
            Err(Refusal::TooDeep)
        };
    };
    if above.contains(&page) {
        return Err(Refusal::Cycle);
    }
    // How deep the page and what is under it goes.
    let height = parents
        .keys()
        .filter_map(|other| line(parents, other).iter().position(|id| *id == page))
        .max()
        .map_or(1, |steps| steps + 1);
    if above.len() + height > MAX_DEPTH {
        return Err(Refusal::TooDeep);
    }
    Ok(())
}

/// A page and everything above it, from the page up.
fn line<'a>(parents: &'a HashMap<String, Option<String>>, page: &'a str) -> Vec<&'a str> {
    let mut line = vec![page];
    let mut current = page;
    while let Some(Some(parent)) = parents.get(current) {
        line.push(parent);
        current = parent;
        // Never happens with checked data, and must not hang the server.
        if line.len() > parents.len() {
            break;
        }
    }
    line
}

/// The order with `page` at `index`, counted from 0. Without an index, or with
/// one past the end, it goes last. `siblings` may already have the page.
pub fn place(siblings: Vec<String>, page: &str, index: Option<usize>) -> (Vec<String>, usize) {
    let mut order = siblings;
    order.retain(|id| id != page);
    let index = index.unwrap_or(order.len()).min(order.len());
    order.insert(index, page.to_owned());
    (order, index)
}

#[derive(Debug, Serialize)]
pub struct Node<T> {
    #[serde(flatten)]
    pub page: T,
    pub children: Vec<Node<T>>,
}

/// Nests pages that come in order, each with its id and parent.
pub fn nest<T>(pages: Vec<(String, Option<String>, T)>) -> Vec<Node<T>> {
    let mut under: HashMap<Option<String>, Vec<(String, T)>> = HashMap::new();
    for (id, parent, page) in pages {
        under.entry(parent).or_default().push((id, page));
    }
    children(&mut under, None)
}

fn children<T>(
    under: &mut HashMap<Option<String>, Vec<(String, T)>>,
    parent: Option<String>,
) -> Vec<Node<T>> {
    under
        .remove(&parent)
        .unwrap_or_default()
        .into_iter()
        .map(|(id, page)| Node {
            page,
            children: children(under, Some(id)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parents(pairs: &[(&str, &str)]) -> HashMap<String, Option<String>> {
        pairs
            .iter()
            .map(|(page, parent)| {
                let parent = (!parent.is_empty()).then(|| (*parent).to_owned());
                ((*page).to_owned(), parent)
            })
            .collect()
    }

    #[test]
    fn a_page_cannot_go_under_itself() {
        let pages = parents(&[("a", ""), ("b", "a"), ("c", "b"), ("d", "")]);
        for parent in ["a", "b", "c"] {
            assert_eq!(
                check_parent(&pages, Some("a"), parent),
                Err(Refusal::Cycle),
                "{parent}"
            );
        }
        assert_eq!(check_parent(&pages, Some("a"), "d"), Ok(()));
        assert_eq!(check_parent(&pages, Some("c"), "a"), Ok(()));
        assert_eq!(check_parent(&pages, None, "c"), Ok(()));
        assert_eq!(check_parent(&pages, None, "x"), Err(Refusal::UnknownParent));
    }

    #[test]
    fn a_tree_goes_only_so_deep() {
        let mut pages = parents(&[("0", ""), ("top", ""), ("under", "top")]);
        for depth in 1..MAX_DEPTH {
            pages.insert(depth.to_string(), Some((depth - 1).to_string()));
        }
        let deepest = (MAX_DEPTH - 1).to_string();
        let above = (MAX_DEPTH - 2).to_string();
        assert_eq!(check_parent(&pages, None, &deepest), Err(Refusal::TooDeep));
        assert_eq!(check_parent(&pages, None, &above), Ok(()));
        // It brings a page along.
        assert_eq!(
            check_parent(&pages, Some("top"), &above),
            Err(Refusal::TooDeep)
        );
        assert_eq!(check_parent(&pages, Some("under"), &above), Ok(()));
    }

    #[test]
    fn a_page_goes_exactly_where_it_is_put() {
        let order = |index| place(vec!["a".into(), "b".into(), "c".into()], "a", index);
        assert_eq!(
            order(Some(1)),
            (vec!["b".into(), "a".into(), "c".into()], 1)
        );
        assert_eq!(order(Some(0)).1, 0);
        assert_eq!(order(Some(99)).1, 2);
        assert_eq!(order(None).1, 2);
        assert_eq!(place(vec![], "x", None), (vec!["x".into()], 0));
    }

    #[test]
    fn nests_in_the_given_order() {
        let page = |id: &str, parent: Option<&str>| {
            (id.to_owned(), parent.map(str::to_owned), id.to_owned())
        };
        let tree = nest(vec![
            page("b", None),
            page("c", Some("a")),
            page("a", None),
            page("d", Some("a")),
        ]);
        let names: Vec<&str> = tree.iter().map(|node| node.page.as_str()).collect();
        assert_eq!(names, ["b", "a"]);
        let names: Vec<&str> = tree[1].children.iter().map(|n| n.page.as_str()).collect();
        assert_eq!(names, ["c", "d"]);
    }
}
