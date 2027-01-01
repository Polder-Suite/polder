//! What an event can hold, and how a mistake in one is repaired.

use polder_core::domain::Invalid;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    alerts::{Cut, DedupKey, Link, Service, Title},
    severity::Severity,
};

#[derive(Debug, Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Action {
    Trigger,
    Resolve,
}

/// As it was sent. Unknown fields are ignored, so a tool that sends more still works.
#[derive(Deserialize)]
pub(super) struct Event {
    action: Action,
    service: String,
    dedup_key: Option<String>,
    /// From 1, the most serious, to 4.
    #[serde(default = "default_severity")]
    severity: i64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    details: Value,
    #[serde(default)]
    links: Vec<String>,
    /// The key of the workspace of the alert. A token of a service has its own, and
    /// does not need it.
    #[serde(default)]
    workspace: Value,
}

fn default_severity() -> i64 {
    3
}

/// An event that can be handled, and how it is stored.
#[derive(Debug, Serialize)]
pub(super) struct Repaired {
    pub action: Action,
    pub service: Service,
    pub dedup_key: Option<DedupKey>,
    pub severity: Severity,
    pub title: Title,
    pub details: Value,
    pub links: Vec<Link>,
    /// Exactly as it was sent.
    #[serde(skip_serializing_if = "Value::is_null")]
    workspace: Value,
}

impl Repaired {
    /// Refuses only what cannot become or end an alert.
    pub fn parse(event: Event) -> Result<Self, Invalid> {
        let service = Service::from_outside(&event.service);
        let dedup_key = event
            .dedup_key
            .map(|key| DedupKey::from_outside(&key))
            .filter(|key| !key.is_empty());
        if service.is_empty() {
            return Err(Invalid::new(
                "The service is empty",
                "Send the key of the service, for example checkout-api",
            ));
        }
        if event.action == Action::Resolve && dedup_key.is_none() {
            return Err(Invalid::new(
                "A resolve event needs a dedup_key",
                "Send the dedup_key of the event that opened the alert",
            ));
        }
        let mut title = Title::from_outside(&event.title);
        if title.is_empty() {
            title = Title::of_service(&service);
        }
        let mut details = event.details;
        if details.is_null() {
            details = json!({});
        }
        remove_null_characters(&mut details);
        Ok(Self {
            action: event.action,
            service,
            dedup_key,
            severity: Severity::nearest(event.severity),
            title,
            details,
            links: event
                .links
                .iter()
                .map(|link| Link::from_outside(link))
                .collect(),
            workspace: event.workspace,
        })
    }

    /// The key of a workspace, when one was sent. What is not a key is unknown, like any
    /// key that is not there.
    pub fn workspace_key(&self) -> Option<String> {
        let key = match &self.workspace {
            Value::Null => return None,
            Value::String(key) => Cut::<200>::from_outside(key).as_str().to_owned(),
            sent => sent.to_string(),
        };
        Some(key).filter(|key| !key.is_empty())
    }
}

/// Postgres cannot store the null character.
fn remove_null_characters(value: &mut Value) {
    match value {
        Value::String(text) => text.retain(|c| c != '\0'),
        Value::Array(items) => items.iter_mut().for_each(remove_null_characters),
        Value::Object(fields) => {
            *fields = std::mem::take(fields)
                .into_iter()
                .map(|(key, mut value)| {
                    remove_null_characters(&mut value);
                    (key.replace('\0', ""), value)
                })
                .collect();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repaired(event: Value) -> Result<Repaired, Invalid> {
        Repaired::parse(serde_json::from_value(event).unwrap())
    }

    #[test]
    fn a_trigger_needs_only_a_service() {
        let event = repaired(json!({ "action": "trigger", "service": " api " })).unwrap();
        assert_eq!(
            json!(event),
            json!({
                "action": "trigger", "service": "api", "dedup_key": null, "severity": 3,
                "title": "Alert for api", "details": {}, "links": [],
            })
        );
        assert!(repaired(json!({ "action": "trigger", "service": "\0 " })).is_err());
    }

    #[test]
    fn what_is_too_long_or_wrong_is_repaired() {
        let event = repaired(json!({
            "action": "trigger",
            "service": "s".repeat(1000),
            "dedup_key": "k".repeat(1000),
            "severity": 99,
            "title": "t".repeat(1000),
            "details": { "a\0": ["b\0"] },
            "links": ["l".repeat(5000)],
        }))
        .unwrap();
        assert_eq!(
            json!(event),
            json!({
                "action": "trigger", "service": "s".repeat(200), "dedup_key": "k".repeat(500),
                "severity": 4, "title": "t".repeat(500), "details": { "a": ["b"] },
                "links": ["l".repeat(2000)],
            })
        );
    }

    #[test]
    fn a_resolve_says_which_alert() {
        let event = json!({ "action": "resolve", "service": "api", "dedup_key": " " });
        assert!(repaired(event).is_err());
        let event = json!({ "action": "resolve", "service": "api", "dedup_key": "a" });
        assert!(repaired(event).is_ok());
    }

    #[test]
    fn a_workspace_is_asked_by_what_was_sent() {
        let key = |workspace: Value| {
            let event = json!({ "action": "trigger", "service": "api", "workspace": workspace });
            repaired(event).unwrap().workspace_key()
        };
        assert_eq!(key(Value::Null), None);
        assert_eq!(key(json!("  ")), None);
        assert_eq!(key(json!(" general ")), Some("general".to_owned()));
        assert_eq!(key(json!(5)), Some("5".to_owned()));
    }
}
