//! What is kept about a change of an item.

use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Copy)]
pub(crate) enum Event {
    Created,
    Changed,
    Moved,
    Commented,
    Deleted,
}

impl Event {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Changed => "changed",
            Self::Moved => "moved",
            Self::Commented => "commented",
            Self::Deleted => "deleted",
        }
    }
}

/// The fields that are different now, each with `from` and `to`.
#[derive(Debug, Default)]
pub(crate) struct Differences(Map<String, Value>);

impl Differences {
    /// For a field that always counts, also when it stays the same.
    pub fn add(&mut self, field: &str, from: Value, to: Value) {
        self.0
            .insert(field.to_owned(), json!({ "from": from, "to": to }));
    }

    /// Leaves out what stays the same. Nothing and an empty list are the same.
    pub fn note(&mut self, field: &str, from: Value, to: Value) {
        let empty = |value: &Value| value.is_null() || value.as_array().is_some_and(Vec::is_empty);
        if from != to && !(empty(&from) && empty(&to)) {
            self.add(field, from, to);
        }
    }

    pub fn into_value(self) -> Value {
        Value::Object(self.0)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn fields(&self) -> Vec<&String> {
        self.0.keys().collect()
    }
}
