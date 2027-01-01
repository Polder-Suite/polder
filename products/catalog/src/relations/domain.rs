//! How items are related, and what is affected when one breaks.

use std::collections::{HashMap, HashSet};

use polder_core::domain::Invalid;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum KnownFrom {
    // The order matters: what a person declared counts more.
    Declared,
    Traffic,
    Found,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum RelationType {
    Needs,
    RunsOn,
    StoredIn,
    PartOf,
}

impl RelationType {
    const ALL: [Self; 4] = [Self::Needs, Self::RunsOn, Self::StoredIn, Self::PartOf];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Needs => "needs",
            Self::RunsOn => "runs_on",
            Self::StoredIn => "stored_in",
            Self::PartOf => "part_of",
        }
    }

    pub fn parse(name: &str) -> Result<Self, Invalid> {
        let found = Self::ALL.into_iter().find(|each| each.as_str() == name);
        found.ok_or_else(|| {
            Invalid::new(
                format!("{name:?} is not a type of relation"),
                format!("Use one of: {}", Self::ALL.map(Self::as_str).join(", ")),
            )
        })
    }
}

/// What a person declares about an item. `item` is the one on the other side, as it was
/// asked: it is looked up before it is saved.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Declared {
    #[serde(rename = "type")]
    pub kind: RelationType,
    pub item: String,
}

/// Points from `item` to `target`, such as `web` `runs_on` `cluster-1`.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Relation {
    pub item: String,
    pub target: String,
    #[sqlx(rename = "type")]
    pub kind: RelationType,
    pub known_from: KnownFrom,
}

impl Relation {
    /// Which of the two breaks when the other does: first the one that is
    /// affected, then the one it depends on.
    fn direction_of_harm(&self) -> (&str, &str) {
        match self.kind {
            RelationType::Needs | RelationType::RunsOn | RelationType::StoredIn => {
                (&self.item, &self.target)
            }
            // A broken part breaks the whole, and not the other way round.
            RelationType::PartOf => (&self.target, &self.item),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// What is affected when it breaks.
    #[default]
    Up,
    /// What it depends on.
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Affected {
    pub key: String,
    pub depth: u32,
    pub known_from: KnownFrom,
}

/// Each item once, at its shortest distance. Sorted by distance and key.
/// Retired items are left out, and nothing is reached through them.
pub fn affected(
    relations: &[Relation],
    retired: &HashSet<String>,
    start: &str,
    direction: Direction,
    max_depth: u32,
) -> Vec<Affected> {
    let mut neighbours: HashMap<&str, Vec<(&str, KnownFrom)>> = HashMap::new();
    for relation in relations {
        let (dependent, dependency) = relation.direction_of_harm();
        let (from, to) = match direction {
            Direction::Up => (dependency, dependent),
            Direction::Down => (dependent, dependency),
        };
        if !retired.contains(to) {
            neighbours
                .entry(from)
                .or_default()
                .push((to, relation.known_from));
        }
    }
    let mut seen = HashSet::from([start]);
    let mut current = vec![start];
    let mut result = Vec::new();
    for depth in 1..=max_depth {
        let mut found: HashMap<&str, KnownFrom> = HashMap::new();
        for (key, known_from) in current
            .iter()
            .filter_map(|key| neighbours.get(key))
            .flatten()
        {
            if !seen.contains(key) {
                let best = found.entry(key).or_insert(*known_from);
                *best = (*best).min(*known_from);
            }
        }
        if found.is_empty() {
            break;
        }
        let mut found: Vec<(&str, KnownFrom)> = found.into_iter().collect();
        found.sort_unstable();
        current = found.iter().map(|(key, _)| *key).collect();
        seen.extend(&current);
        result.extend(found.into_iter().map(|(key, known_from)| Affected {
            key: key.to_owned(),
            depth,
            known_from,
        }));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relation(item: &str, kind: RelationType, target: &str, known_from: KnownFrom) -> Relation {
        Relation {
            item: item.to_owned(),
            target: target.to_owned(),
            kind,
            known_from,
        }
    }

    fn needs(item: &str, target: &str, known_from: KnownFrom) -> Relation {
        relation(item, RelationType::Needs, target, known_from)
    }

    fn shop() -> Vec<Relation> {
        vec![
            needs("web", "checkout", KnownFrom::Traffic),
            needs("app", "checkout", KnownFrom::Declared),
            needs("checkout", "payments", KnownFrom::Declared),
            needs("web", "payments", KnownFrom::Declared),
        ]
    }

    fn keys(affected: &[Affected]) -> Vec<(&str, u32)> {
        affected.iter().map(|a| (a.key.as_str(), a.depth)).collect()
    }

    fn reach(relations: &[Relation], start: &str, direction: Direction) -> Vec<Affected> {
        affected(relations, &HashSet::new(), start, direction, 100)
    }

    #[test]
    fn every_type_is_read_as_it_is_written() {
        for kind in RelationType::ALL {
            assert_eq!(RelationType::parse(kind.as_str()), Ok(kind));
            assert_eq!(serde_json::json!(kind), kind.as_str());
        }
        let error = RelationType::parse("likes").unwrap_err();
        assert_eq!(
            error.to_string(),
            "\"likes\" is not a type of relation. \
             Use one of: needs, runs_on, stored_in, part_of"
        );
    }

    #[test]
    fn up_finds_what_uses_it_at_the_shortest_distance() {
        let found = reach(&shop(), "payments", Direction::Up);
        assert_eq!(keys(&found), [("checkout", 1), ("web", 1), ("app", 2)]);
    }

    #[test]
    fn down_finds_what_it_needs() {
        let found = reach(&shop(), "app", Direction::Down);
        assert_eq!(keys(&found), [("checkout", 1), ("payments", 2)]);
    }

    #[test]
    fn it_stops_at_the_depth() {
        let found = affected(&shop(), &HashSet::new(), "payments", Direction::Up, 1);
        assert_eq!(keys(&found), [("checkout", 1), ("web", 1)]);
    }

    #[test]
    fn a_circle_ends_and_leaves_out_the_start() {
        let circle = [
            needs("a", "b", KnownFrom::Declared),
            needs("b", "c", KnownFrom::Declared),
            needs("c", "a", KnownFrom::Declared),
        ];
        let found = reach(&circle, "a", Direction::Down);
        assert_eq!(keys(&found), [("b", 1), ("c", 2)]);
    }

    #[test]
    fn declared_counts_more_than_what_a_source_says() {
        let both = [
            needs("web", "checkout", KnownFrom::Traffic),
            relation("web", RelationType::RunsOn, "checkout", KnownFrom::Declared),
        ];
        let found = reach(&both, "checkout", Direction::Up);
        assert_eq!(found[0].known_from, KnownFrom::Declared);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn what_runs_on_or_is_stored_in_something_breaks_with_it() {
        let relations = [
            relation("db", RelationType::RunsOn, "server", KnownFrom::Found),
            relation("files", RelationType::StoredIn, "db", KnownFrom::Declared),
        ];
        let found = reach(&relations, "server", Direction::Up);
        assert_eq!(keys(&found), [("db", 1), ("files", 2)]);
        assert_eq!(reach(&relations, "files", Direction::Up), []);
    }

    #[test]
    fn a_broken_part_breaks_the_whole_and_not_the_other_way_round() {
        let relations = [
            relation("node", RelationType::PartOf, "cluster", KnownFrom::Declared),
            relation("web", RelationType::RunsOn, "cluster", KnownFrom::Declared),
        ];
        let found = reach(&relations, "node", Direction::Up);
        assert_eq!(keys(&found), [("cluster", 1), ("web", 2)]);
        let found = reach(&relations, "cluster", Direction::Up);
        assert_eq!(keys(&found), [("web", 1)]);
        let found = reach(&relations, "web", Direction::Down);
        assert_eq!(keys(&found), [("cluster", 1), ("node", 2)]);
        assert_eq!(reach(&relations, "node", Direction::Down), []);
    }

    #[test]
    fn nothing_is_reached_through_a_retired_item() {
        let retired = HashSet::from(["checkout".to_owned()]);
        let found = affected(&shop(), &retired, "payments", Direction::Up, 5);
        assert_eq!(keys(&found), [("web", 1)]);
        // Its own impact can still be asked for.
        let found = affected(&shop(), &retired, "checkout", Direction::Up, 5);
        assert_eq!(keys(&found), [("app", 1), ("web", 1)]);
    }

    #[test]
    fn an_unknown_item_affects_nothing() {
        assert_eq!(reach(&shop(), "nothing", Direction::Up), []);
    }
}
