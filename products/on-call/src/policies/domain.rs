//! What can be saved in an escalation policy.

use polder_core::domain::{Invalid, Key};
use serde::Serialize;

use super::escalation::{Step, Target};

const LONGEST_WAIT_MINUTES: u32 = 7 * 24 * 60;

/// Steps that can be saved. Whether their people and schedules exist is for the database
/// to say.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub(super) struct Steps(Vec<Step>);

impl Steps {
    pub fn parse(steps: Vec<Step>) -> Result<Self, Invalid> {
        if steps.is_empty() || steps.len() > 20 {
            return Err(Invalid::new(
                "A policy needs 1 to 20 steps",
                "Send at least one step with a person or a schedule",
            ));
        }
        if !steps.is_sorted_by(|a, b| a.after_minutes < b.after_minutes) {
            return Err(Invalid::new(
                "The steps are not in order",
                "Give every step a higher after_minutes than the one before it",
            ));
        }
        if steps
            .iter()
            .any(|step| step.after_minutes > LONGEST_WAIT_MINUTES)
        {
            return Err(Invalid::new(
                "A step waits longer than a week",
                format!("Use at most {LONGEST_WAIT_MINUTES} for after_minutes"),
            ));
        }
        if steps.iter().any(|step| step.notify.is_empty()) {
            return Err(Invalid::new(
                "A step does not say how to notify",
                "Add push, sms or call to notify",
            ));
        }
        Ok(Self(steps))
    }

    pub fn people(&self) -> Vec<String> {
        people_in(&self.0)
    }

    pub fn schedules(&self) -> Vec<String> {
        schedules_in(&self.0)
    }
}

/// The services of a policy, in order and each of them once.
pub(super) fn services(mut keys: Vec<String>) -> Result<Vec<Key>, Invalid> {
    keys.sort();
    keys.dedup();
    keys.iter().map(|key| Key::parse("service", key)).collect()
}

pub(super) fn people_in(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .filter_map(|step| match &step.target {
            Target::Person(key) => Some(key.clone()),
            Target::Schedule(_) => None,
        })
        .collect()
}

pub(crate) fn schedules_in(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .filter_map(|step| match &step.target {
            Target::Schedule(id) => Some(id.clone()),
            Target::Person(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{super::escalation::Method, *};

    fn step(after_minutes: u32, target: Target) -> Step {
        Step {
            after_minutes,
            target,
            notify: vec![Method::Push],
        }
    }

    fn noor(after_minutes: u32) -> Step {
        step(after_minutes, Target::Person("noor".to_owned()))
    }

    #[test]
    fn steps_are_in_order_and_say_how_to_notify() {
        let silent = Step {
            notify: Vec::new(),
            ..noor(0)
        };
        for (steps, title) in [
            (Vec::new(), "A policy needs 1 to 20 steps"),
            ((0..21).map(noor).collect(), "A policy needs 1 to 20 steps"),
            (vec![noor(5), noor(5)], "The steps are not in order"),
            (
                vec![noor(0), noor(10_081)],
                "A step waits longer than a week",
            ),
            (vec![silent], "A step does not say how to notify"),
        ] {
            assert_eq!(Steps::parse(steps).unwrap_err().title, title);
        }
    }

    #[test]
    fn steps_know_whom_and_what_they_page() {
        let payments = step(5, Target::Schedule("payments".to_owned()));
        let steps = Steps::parse(vec![noor(0), payments]).unwrap();
        assert_eq!(steps.people(), ["noor"]);
        assert_eq!(steps.schedules(), ["payments"]);
    }

    #[test]
    fn services_are_sorted_and_named_once() {
        let keys = |keys: &[&str]| services(keys.iter().map(|key| (*key).to_owned()).collect());
        let found = keys(&["search", "ads", "search"]).unwrap();
        let found: Vec<&str> = found.iter().map(Key::as_str).collect();
        assert_eq!(found, ["ads", "search"]);
        assert!(keys(&["ads", "No Key"]).is_err());
    }
}
