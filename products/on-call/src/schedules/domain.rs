//! What can be saved in a schedule, and which dates make sense.

use chrono::{DateTime, Datelike, TimeDelta, Utc};
use polder_core::domain::{Invalid, Name};
use serde::Serialize;

use super::rotation::Rotation;

/// A rotation that can be saved. Whether its people exist is for the database to say.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub(super) struct CheckedRotation(Rotation);

impl CheckedRotation {
    pub fn parse(mut rotation: Rotation) -> Result<Self, Invalid> {
        if rotation.people.is_empty() || rotation.people.len() > 100 {
            return Err(Invalid::new(
                "A schedule needs 1 to 100 people",
                "Send their keys in people, in the order of their turns",
            ));
        }
        if !(1..=365).contains(&rotation.shift_days) {
            return Err(Invalid::new(
                "shift_days is not valid",
                "Use 1 to 365, for example 7 for a week",
            ));
        }
        check_year(rotation.starts_on.year())?;
        rotation.name = Name::parse("name", &rotation.name)?.into_string();
        Ok(Self(rotation))
    }

    pub fn people(&self) -> &[String] {
        &self.0.people
    }
}

/// A stretch of time with a start before its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Period {
    from: DateTime<Utc>,
    until: DateTime<Utc>,
}

impl Period {
    /// To show the shifts in it.
    pub fn of_shifts(from: DateTime<Utc>, until: DateTime<Utc>) -> Result<Self, Invalid> {
        check_year(from.year())?;
        check_year(until.year())?;
        // In the autumn, 92 days on the calendar last an hour longer.
        if from >= until || until - from > TimeDelta::days(92) + TimeDelta::hours(1) {
            return Err(Invalid::new(
                "The period is not valid",
                "Send a value for until that is later than from, by at most 92 days",
            ));
        }
        Ok(Self { from, until })
    }

    /// In which someone takes over.
    pub fn of_override(from: DateTime<Utc>, until: DateTime<Utc>) -> Result<Self, Invalid> {
        if from >= until {
            return Err(Invalid::new(
                "The override ends before it starts",
                "Send a value for until that is later than from",
            ));
        }
        check_year(from.year())?;
        check_year(until.year())?;
        Ok(Self { from, until })
    }

    pub fn from(self) -> DateTime<Utc> {
        self.from
    }

    pub fn until(self) -> DateTime<Utc> {
        self.until
    }
}

/// Dates far away only come from mistakes, and date math can fail on them.
pub(crate) fn check_year(year: i32) -> Result<(), Invalid> {
    if (2000..2200).contains(&year) {
        Ok(())
    } else {
        Err(Invalid::new(
            format!("The year {year} is not valid"),
            "Use a date between 2000 and 2200",
        ))
    }
}

#[cfg(test)]
mod tests {
    use chrono_tz::Tz;

    use super::*;

    fn rotation() -> Rotation {
        Rotation {
            name: " Payments ".to_owned(),
            time_zone: Tz::Europe__Amsterdam,
            starts_on: "2027-01-04".parse().unwrap(),
            handoff_time: "09:00:00".parse().unwrap(),
            shift_days: 7,
            people: vec!["noor".to_owned()],
        }
    }

    fn day(text: &str) -> DateTime<Utc> {
        format!("{text}T00:00:00Z").parse().unwrap()
    }

    #[test]
    fn a_rotation_has_a_name_that_fits_and_people() {
        let checked = CheckedRotation::parse(rotation()).unwrap();
        assert_eq!(checked.0.name, "Payments");
        for (wrong, title) in [
            (
                Rotation {
                    name: "x".repeat(101),
                    ..rotation()
                },
                "The name is empty or too long",
            ),
            (
                Rotation {
                    people: vec!["noor".to_owned(); 101],
                    ..rotation()
                },
                "A schedule needs 1 to 100 people",
            ),
            (
                Rotation {
                    shift_days: 0,
                    ..rotation()
                },
                "shift_days is not valid",
            ),
        ] {
            assert_eq!(CheckedRotation::parse(wrong).unwrap_err().title, title);
        }
    }

    #[test]
    fn a_period_ends_after_it_starts() {
        let (first, second) = (day("2027-01-04"), day("2027-01-05"));
        assert!(Period::of_shifts(first, second).is_ok());
        assert!(Period::of_override(first, second).is_ok());
        assert!(Period::of_shifts(second, first).is_err());
        assert!(Period::of_override(first, first).is_err());
        // Only what is shown has a longest time.
        assert!(Period::of_shifts(first, day("2027-06-01")).is_err());
        assert!(Period::of_override(first, day("2027-06-01")).is_ok());
        assert!(Period::of_override(first, day("2200-01-01")).is_err());
    }
}
