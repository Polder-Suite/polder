//! How serious an alert or incident is: from 1, the most serious, to 4.

use polder_core::domain::Invalid;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(transparent)]
#[sqlx(transparent)]
pub(crate) struct Severity(i16);

impl Severity {
    pub const MOST_SERIOUS: Self = Self(1);

    pub fn parse(severity: i64) -> Result<Self, Invalid> {
        let nearest = Self::nearest(severity);
        if i64::from(nearest.0) == severity {
            Ok(nearest)
        } else {
            Err(Invalid::new(
                "The severity must be 1, 2, 3 or 4",
                "Send 1 for the most serious and 4 for the least",
            ))
        }
    }

    /// For an event, which is repaired and not refused.
    pub fn nearest(severity: i64) -> Self {
        Self(severity.clamp(1, 4) as i16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_severity_is_one_to_four() {
        for severity in 1..=4 {
            assert_eq!(
                Severity::parse(severity),
                Ok(Severity::nearest(severity)),
                "{severity}"
            );
        }
        for severity in [i64::MIN, 0, 5, 65_537, i64::MAX] {
            assert!(Severity::parse(severity).is_err(), "{severity}");
        }
    }

    #[test]
    fn a_severity_of_an_event_is_moved_to_the_nearest() {
        assert_eq!(Severity::nearest(-3), Severity::MOST_SERIOUS);
        assert_eq!(Ok(Severity::nearest(99)), Severity::parse(4));
    }
}
