//! What is true of an item, whoever asks.

use polder_core::{
    domain::{FreeText, Invalid, Key, Name},
    error::ApiError,
};
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::types::Json;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum Kind {
    Service,
    Server,
    Cluster,
    Database,
    Queue,
    Storage,
    Domain,
    Certificate,
    Vendor,
    Other,
}

impl Kind {
    pub const ALL: [Self; 10] = [
        Self::Service,
        Self::Server,
        Self::Cluster,
        Self::Database,
        Self::Queue,
        Self::Storage,
        Self::Domain,
        Self::Certificate,
        Self::Vendor,
        Self::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Service => "service",
            Self::Server => "server",
            Self::Cluster => "cluster",
            Self::Database => "database",
            Self::Queue => "queue",
            Self::Storage => "storage",
            Self::Domain => "domain",
            Self::Certificate => "certificate",
            Self::Vendor => "vendor",
            Self::Other => "other",
        }
    }

    pub fn parse(kind: &str) -> Result<Self, Invalid> {
        one_of("kind", kind, &Self::ALL, Self::as_str)
    }
}

/// Only people set it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum Lifecycle {
    Planned,
    #[default]
    Live,
    Retired,
}

impl Lifecycle {
    pub const ALL: [Self; 3] = [Self::Planned, Self::Live, Self::Retired];

    fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Live => "live",
            Self::Retired => "retired",
        }
    }

    pub fn parse(lifecycle: &str) -> Result<Self, Invalid> {
        one_of("lifecycle", lifecycle, &Self::ALL, Self::as_str)
    }
}

fn one_of<T: Copy>(
    what: &str,
    value: &str,
    all: &[T],
    name: fn(T) -> &'static str,
) -> Result<T, Invalid> {
    let found = all.iter().find(|each| name(**each) == value);
    found.copied().ok_or_else(|| {
        let names: Vec<&str> = all.iter().map(|each| name(*each)).collect();
        Invalid::new(
            format!("{value:?} is not a {what}"),
            format!("Use one of: {}", names.join(", ")),
        )
    })
}

/// A flat object with text, numbers and true or false.
#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub struct Properties(Json<Map<String, Value>>);

impl Properties {
    const MAX: usize = 50;
    const MAX_TEXT: usize = 1000;

    pub fn parse(properties: Map<String, Value>) -> Result<Self, Invalid> {
        if properties.len() > Self::MAX {
            return Err(Invalid::new(
                "There are too many properties",
                format!("Use at most {} on one item", Self::MAX),
            ));
        }
        for (name, value) in &properties {
            Key::parse("property", name)?;
            let fits = match value {
                Value::String(text) => text.chars().count() <= Self::MAX_TEXT,
                Value::Number(_) | Value::Bool(_) => true,
                Value::Null | Value::Array(_) | Value::Object(_) => false,
            };
            if !fits {
                return Err(Invalid::new(
                    format!("The value of the property {name} cannot be used"),
                    format!(
                        "Use text of at most {} characters, a number, true or false",
                        Self::MAX_TEXT
                    ),
                ));
            }
        }
        Ok(Self(Json(properties)))
    }

    /// These with `others` added. A property that both have gets the value of `others`.
    pub fn with(self, others: Map<String, Value>) -> Result<Self, Invalid> {
        let mut all = self.0.0;
        all.extend(others);
        Self::parse(all)
    }
}

/// One property to filter on.
pub struct PropertyFilter {
    pub name: String,
    pub value: String,
}

impl PropertyFilter {
    /// Only the first colon separates the name from the value.
    pub fn parse(text: &str) -> Result<Self, Invalid> {
        let (name, value) = text.split_once(':').ok_or_else(|| {
            Invalid::new(
                format!("{text:?} is not a property filter"),
                "Write it as name:value, for example property=environment:production",
            )
        })?;
        Ok(Self {
            name: name.to_owned(),
            value: value.to_owned(),
        })
    }
}

pub const MAX_DESCRIPTION: usize = 10_000;
pub type Description = FreeText<MAX_DESCRIPTION>;

/// An empty name is the same as leaving it out: then a source fills it in, or the key is
/// the name.
pub fn parse_name(name: Option<&str>) -> Result<Option<Name>, Invalid> {
    name.filter(|name| !name.trim().is_empty())
        .map(|name| Name::parse("name", name))
        .transpose()
}

/// The fields a person sets. An empty one is filled in by a source, if any.
#[derive(Debug, Default, Serialize)]
pub struct SetByHand {
    /// What was asked. It is looked up, and is empty when it is read back: leaving it out
    /// keeps the item where it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    pub name: Option<Name>,
    pub description: Option<Description>,
    /// The key of a team.
    pub owner: Option<Key>,
    pub kind: Option<Kind>,
    pub properties: Properties,
    pub lifecycle: Lifecycle,
}

/// What people and sources say together.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Item {
    pub key: Key,
    /// The key of its workspace.
    pub workspace: String,
    pub name: String,
    pub description: Option<String>,
    pub owner: Option<Key>,
    pub kind: Kind,
    pub properties: Value,
    pub lifecycle: Lifecycle,
    /// Every source that knew this item stopped seeing it.
    pub missing: bool,
}

/// What an agent may not do to an item that exists.
pub fn check_agent_change(before: &Item, after: &Item) -> Result<(), ApiError> {
    let refused =
        |title: &str, fix: &str| Err(ApiError::forbidden("agent_not_allowed", title, fix));
    if before.owner != after.owner {
        // This changes who gets paged.
        let what = if before.kind == Kind::Service {
            "a service"
        } else {
            "an item"
        };
        return refused(
            &format!("An agent cannot give {what} to another team by itself"),
            "Leave the owner as it is, or ask the person you act for to change it",
        );
    }
    if before.kind != after.kind {
        return refused(
            "An agent cannot change the kind of an item by itself",
            "Leave the kind as it is, or ask the person you act for to change it",
        );
    }
    if (before.lifecycle == Lifecycle::Retired) != (after.lifecycle == Lifecycle::Retired) {
        return refused(
            "An agent cannot retire an item or bring it back by itself",
            "Leave the lifecycle as it is, or ask the person you act for to change it",
        );
    }
    Ok(())
}

pub fn check_kind(item: &Item, only: Kind) -> Result<(), ApiError> {
    if item.kind == only {
        return Ok(());
    }
    let (key, kind, only) = (&item.key, item.kind.as_str(), only.as_str());
    Err(ApiError::conflict(
        "other_kind",
        format!("{key} is a {kind}, not a {only}"),
        format!("Use /v1/items/{key}, or choose another key"),
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn every_kind_and_lifecycle_is_read_as_it_is_written() {
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.as_str()), Ok(kind));
            assert_eq!(json!(kind), kind.as_str());
        }
        for lifecycle in Lifecycle::ALL {
            assert_eq!(Lifecycle::parse(lifecycle.as_str()), Ok(lifecycle));
            assert_eq!(json!(lifecycle), lifecycle.as_str());
        }
        let error = Lifecycle::parse("dead").unwrap_err();
        assert_eq!(
            error.to_string(),
            "\"dead\" is not a lifecycle. Use one of: planned, live, retired"
        );
        assert!(Kind::parse("Service").is_err());
    }

    #[test]
    fn properties_stay_flat_and_few() {
        let some = Properties::parse(map(json!({ "a": "x", "b": 1, "c": true }))).unwrap();
        let more = some.with(map(json!({ "a": "y", "d": 2 }))).unwrap();
        assert_eq!(json!(more), json!({ "a": "y", "b": 1, "c": true, "d": 2 }));
        for bad in [
            json!({ "A": 1 }),
            json!({ "a": null }),
            json!({ "a": [] }),
            json!({ "a": {} }),
            json!({ "a": "x".repeat(1001) }),
        ] {
            assert!(Properties::parse(map(bad.clone())).is_err(), "{bad}");
        }
        let many = |from: usize| {
            (from..from + 50)
                .map(|n| (format!("p{n}"), json!(n)))
                .collect()
        };
        let full = Properties::parse(many(0)).unwrap();
        assert!(full.clone().with(many(0)).is_ok());
        assert!(full.with(many(1)).is_err());
    }

    #[test]
    fn an_empty_name_is_left_out() {
        assert_eq!(parse_name(Some("  ")), Ok(None));
        assert_eq!(parse_name(None), Ok(None));
        assert_eq!(parse_name(Some(" Web ")).unwrap().unwrap().as_str(), "Web");
        assert!(parse_name(Some(&"x".repeat(101))).is_err());
    }
}
