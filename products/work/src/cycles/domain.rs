//! What is true of a cycle, whoever asks.

use chrono::NaiveDate;
use polder_core::domain::{FreeText, Invalid, Text};
use serde::Serialize;

/// Like `polder_core::domain::Name`, which words its errors in another way.
pub(super) type CycleName = Text<100>;
pub(super) type Goal = FreeText<1000>;

/// The id of a cycle that exists. Only the database gives one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub(crate) struct CycleId(String);

impl CycleId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub(super) enum State {
    Planned,
    Active,
    Completed,
}

impl State {
    const ALL: [Self; 3] = [Self::Planned, Self::Active, Self::Completed];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Active => "active",
            Self::Completed => "completed",
        }
    }

    pub fn parse(state: &str) -> Result<Self, Invalid> {
        Self::ALL
            .into_iter()
            .find(|found| found.as_str() == state)
            .ok_or_else(|| {
                Invalid::new(
                    format!("There is no state {state:?}"),
                    "Use planned, active or completed",
                )
            })
    }
}

/// What can be changed about a cycle. It does not end before it starts.
#[derive(Debug)]
pub(super) struct Plan {
    name: CycleName,
    goal: Option<Goal>,
    starts_on: NaiveDate,
    ends_on: NaiveDate,
}

impl Plan {
    pub fn parse(
        name: &str,
        goal: Option<String>,
        starts_on: NaiveDate,
        ends_on: NaiveDate,
    ) -> Result<Self, Invalid> {
        let goal = goal.map(|goal| Goal::parse("goal", goal)).transpose()?;
        if ends_on < starts_on {
            return Err(Invalid::new(
                "The cycle ends before it starts",
                "Send an ends_on that is not before starts_on",
            ));
        }
        Ok(Self {
            name: CycleName::parse("name", name)?,
            goal,
            starts_on,
            ends_on,
        })
    }

    pub fn name(&self) -> &CycleName {
        &self.name
    }

    pub fn goal(&self) -> Option<&Goal> {
        self.goal.as_ref()
    }

    pub fn starts_on(&self) -> NaiveDate {
        self.starts_on
    }

    pub fn ends_on(&self) -> NaiveDate {
        self.ends_on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cycle_can_be_one_day_but_not_end_before_it_starts() {
        let day = |day| NaiveDate::from_ymd_opt(2027, 1, day).unwrap();
        let plan = Plan::parse(" Week 1 ", Some(String::new()), day(4), day(4)).unwrap();
        assert_eq!(plan.name().as_str(), "Week 1");
        assert_eq!(plan.goal().map(Goal::as_str), Some(""));
        let error = Plan::parse("Week 1", None, day(4), day(3)).unwrap_err();
        assert_eq!(error.title, "The cycle ends before it starts");
        assert!(Plan::parse(" ", None, day(4), day(4)).is_err());
        assert!(Plan::parse("Week 1", Some("x".repeat(1001)), day(4), day(4)).is_err());
    }

    #[test]
    fn a_state_is_one_of_three() {
        for state in State::ALL {
            assert_eq!(State::parse(state.as_str()), Ok(state));
        }
        assert!(State::parse("Active").is_err());
    }
}
