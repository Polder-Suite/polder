//! What is affected when a service breaks. Pure: no database.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum KnownFrom {
    // The order matters: what a person declared counts more.
    Declared,
    Traffic,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Dependency {
    pub service: String,
    pub needs: String,
    pub known_from: KnownFrom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// What uses it.
    #[default]
    Up,
    /// What it needs.
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Affected {
    pub key: String,
    pub depth: u32,
    pub known_from: KnownFrom,
}

/// Each service once, at its shortest distance. Sorted by distance and key.
pub fn affected(
    dependencies: &[Dependency],
    start: &str,
    direction: Direction,
    max_depth: u32,
) -> Vec<Affected> {
    let mut neighbours: HashMap<&str, Vec<(&str, KnownFrom)>> = HashMap::new();
    for dependency in dependencies {
        let (from, to) = match direction {
            Direction::Up => (&dependency.needs, &dependency.service),
            Direction::Down => (&dependency.service, &dependency.needs),
        };
        neighbours
            .entry(from)
            .or_default()
            .push((to, dependency.known_from));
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

    fn needs(service: &str, needs: &str, known_from: KnownFrom) -> Dependency {
        Dependency {
            service: service.to_owned(),
            needs: needs.to_owned(),
            known_from,
        }
    }

    fn shop() -> Vec<Dependency> {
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

    #[test]
    fn up_finds_what_uses_it_at_the_shortest_distance() {
        let found = affected(&shop(), "payments", Direction::Up, 5);
        assert_eq!(keys(&found), [("checkout", 1), ("web", 1), ("app", 2)]);
    }

    #[test]
    fn down_finds_what_it_needs() {
        let found = affected(&shop(), "app", Direction::Down, 5);
        assert_eq!(keys(&found), [("checkout", 1), ("payments", 2)]);
    }

    #[test]
    fn it_stops_at_the_depth() {
        let found = affected(&shop(), "payments", Direction::Up, 1);
        assert_eq!(keys(&found), [("checkout", 1), ("web", 1)]);
    }

    #[test]
    fn a_circle_ends_and_leaves_out_the_start() {
        let circle = [
            needs("a", "b", KnownFrom::Declared),
            needs("b", "c", KnownFrom::Declared),
            needs("c", "a", KnownFrom::Declared),
        ];
        let found = affected(&circle, "a", Direction::Down, 100);
        assert_eq!(keys(&found), [("b", 1), ("c", 2)]);
    }

    #[test]
    fn declared_counts_more_than_traffic() {
        let both = [
            needs("web", "checkout", KnownFrom::Traffic),
            needs("web", "checkout", KnownFrom::Declared),
        ];
        let found = affected(&both, "checkout", Direction::Up, 1);
        assert_eq!(found[0].known_from, KnownFrom::Declared);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn an_unknown_service_affects_nothing() {
        assert_eq!(affected(&shop(), "nothing", Direction::Up, 5), []);
    }
}
