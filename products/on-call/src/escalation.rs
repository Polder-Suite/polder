//! Who gets paged and when. Pure: no database and no real clock.

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Counted from the start of the alert.
    pub after_minutes: u32,
    #[serde(flatten)]
    pub target: Target,
    pub notify: Vec<Method>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Person(String),
    Schedule(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    Push,
    Sms,
    Call,
}

impl Target {
    /// Whether it is one of these schedules.
    pub fn is_one_of(&self, schedules: &[String]) -> bool {
        matches!(self, Self::Schedule(id) if schedules.contains(id))
    }
}

/// How far an alert is. Only an alert that nobody has taken moves on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// Moves back in time when steps run early, so the waits between them stay the same.
    pub started_at: DateTime<Utc>,
    pub next_step: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Page {
        step: usize,
        person: String,
        notify: Vec<Method>,
    },
    NobodyOnCall {
        step: usize,
    },
}

fn due_at(steps: &[Step], position: Position) -> Option<DateTime<Utc>> {
    let step = steps.get(position.next_step)?;
    Some(position.started_at + TimeDelta::minutes(i64::from(step.after_minutes)))
}

/// Runs every step that is due. When a step reaches nobody, the next one runs
/// right away. Also returns when to come back, or nothing after the last step.
pub fn advance(
    steps: &[Step],
    mut position: Position,
    now: DateTime<Utc>,
    who: impl Fn(&Target) -> Option<String>,
) -> (Vec<Outcome>, Position, Option<DateTime<Utc>>) {
    let mut outcomes = Vec::new();
    while due_at(steps, position).is_some_and(|due| due <= now) {
        let step = position.next_step;
        position.next_step += 1;
        match who(&steps[step].target) {
            Some(person) => outcomes.push(Outcome::Page {
                step,
                person,
                notify: steps[step].notify.clone(),
            }),
            None => {
                outcomes.push(Outcome::NobodyOnCall { step });
                position = run_next_now(steps, position, now).unwrap_or(position);
            }
        }
    }
    (outcomes, position, due_at(steps, position))
}

/// Makes the next step due now. Returns nothing when there is none left.
pub fn run_next_now(steps: &[Step], position: Position, now: DateTime<Utc>) -> Option<Position> {
    let early = due_at(steps, position)? - now;
    Some(Position {
        started_at: position.started_at - early.max(TimeDelta::zero()),
        ..position
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minute(minutes: i64) -> DateTime<Utc> {
        "2027-01-04T14:00:00Z".parse::<DateTime<Utc>>().unwrap() + TimeDelta::minutes(minutes)
    }

    fn steps() -> Vec<Step> {
        [(0, "noor"), (5, "eva"), (15, "sam")]
            .map(|(after_minutes, person)| Step {
                after_minutes,
                target: Target::Person(person.to_owned()),
                notify: vec![Method::Push],
            })
            .to_vec()
    }

    fn at_start() -> Position {
        Position {
            started_at: minute(0),
            next_step: 0,
        }
    }

    fn everyone(target: &Target) -> Option<String> {
        match target {
            Target::Person(name) | Target::Schedule(name) => Some(name.clone()),
        }
    }

    fn page(step: usize, person: &str) -> Outcome {
        Outcome::Page {
            step,
            person: person.to_owned(),
            notify: vec![Method::Push],
        }
    }

    #[test]
    fn steps_run_when_they_are_due() {
        let steps = steps();
        let (outcomes, position, next) = advance(&steps, at_start(), minute(0), everyone);
        assert_eq!(outcomes, [page(0, "noor")]);
        assert_eq!(next, Some(minute(5)));

        let (outcomes, position, next) = advance(&steps, position, minute(4), everyone);
        assert_eq!(outcomes, []);
        assert_eq!(next, Some(minute(5)));

        let (outcomes, position, next) = advance(&steps, position, minute(5), everyone);
        assert_eq!(outcomes, [page(1, "eva")]);
        assert_eq!(next, Some(minute(15)));

        let (outcomes, _, next) = advance(&steps, position, minute(15), everyone);
        assert_eq!(outcomes, [page(2, "sam")]);
        assert_eq!(next, None);
    }

    #[test]
    fn after_a_standstill_every_missed_step_runs() {
        let (outcomes, _, next) = advance(&steps(), at_start(), minute(6), everyone);
        assert_eq!(outcomes, [page(0, "noor"), page(1, "eva")]);
        assert_eq!(next, Some(minute(15)));
    }

    #[test]
    fn a_step_without_anyone_passes_on_right_away() {
        let who = |target: &Target| everyone(target).filter(|person| person != "noor");
        let (outcomes, _, next) = advance(&steps(), at_start(), minute(0), who);
        assert_eq!(
            outcomes,
            [Outcome::NobodyOnCall { step: 0 }, page(1, "eva")]
        );
        // Sam still comes ten minutes after Eva.
        assert_eq!(next, Some(minute(10)));
    }

    #[test]
    fn it_ends_when_nobody_can_be_reached() {
        let (outcomes, _, next) = advance(&steps(), at_start(), minute(0), |_| None);
        assert_eq!(outcomes.len(), 3);
        assert_eq!(next, None);
    }

    #[test]
    fn running_the_next_step_early_keeps_the_waits() {
        let steps = steps();
        let (_, position, _) = advance(&steps, at_start(), minute(0), everyone);
        let position = run_next_now(&steps, position, minute(2)).unwrap();
        let (outcomes, _, next) = advance(&steps, position, minute(2), everyone);
        assert_eq!(outcomes, [page(1, "eva")]);
        assert_eq!(next, Some(minute(12)));
    }

    #[test]
    fn a_late_step_does_not_push_the_others_back() {
        let steps = steps();
        assert_eq!(
            run_next_now(&steps, at_start(), minute(3)),
            Some(at_start())
        );
    }

    #[test]
    fn there_is_nothing_after_the_last_step() {
        let position = Position {
            next_step: 3,
            ..at_start()
        };
        assert_eq!(run_next_now(&steps(), position, minute(20)), None);
    }

    #[test]
    fn steps_read_well_as_json() {
        let text = r#"{"after_minutes":5,"schedule":"payments","notify":["push","call"]}"#;
        let step: Step = serde_json::from_str(text).unwrap();
        assert_eq!(step.target, Target::Schedule("payments".to_owned()));
        assert_eq!(serde_json::to_string(&step).unwrap(), text);
    }
}
