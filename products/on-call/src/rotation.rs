//! Who is on call at a moment. Pure: no database and no real clock.

use chrono::{DateTime, Days, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

/// People take turns, each for a fixed number of days. The change of shift is
/// in local time, so it stays at the same hour when the clock changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rotation {
    pub name: String,
    pub time_zone: Tz,
    /// The first shift starts on this day.
    pub starts_on: NaiveDate,
    pub handoff_time: NaiveTime,
    pub shift_days: u16,
    pub people: Vec<String>,
}

/// Someone takes over for a while, whoever the rotation says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Override {
    pub person: String,
    pub from: DateTime<Utc>,
    pub until: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shift {
    pub person: String,
    /// When someone else, or nobody, takes over. Empty when that never happens.
    pub until: Option<DateTime<Utc>>,
}

/// Later overrides in the list win from earlier ones.
pub fn on_call(rotation: &Rotation, overrides: &[Override], at: DateTime<Utc>) -> Option<Shift> {
    let person = person_at(rotation, overrides, at)?;
    let mut moment = at;
    // After every person and every override has had a change, nothing new can follow.
    let changes = rotation.people.len() + 2 * overrides.len() + 1;
    for _ in 0..changes {
        let Some(next) = next_change(rotation, overrides, moment) else {
            break;
        };
        if person_at(rotation, overrides, next).as_ref() != Some(&person) {
            return Some(Shift {
                person,
                until: Some(next),
            });
        }
        moment = next;
    }
    Some(Shift {
        person,
        until: None,
    })
}

fn person_at(rotation: &Rotation, overrides: &[Override], at: DateTime<Utc>) -> Option<String> {
    let taken_over = overrides
        .iter()
        .rev()
        .find(|o| o.from <= at && at < o.until)
        .map(|o| o.person.clone());
    taken_over.or_else(|| {
        let turn = turn_at(rotation, at)? as usize;
        let index = turn.checked_rem(rotation.people.len())?;
        rotation.people.get(index).cloned()
    })
}

fn next_change(
    rotation: &Rotation,
    overrides: &[Override],
    after: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let next_turn = turn_at(rotation, after).map_or(0, |turn| turn + 1);
    overrides
        .iter()
        .flat_map(|o| [o.from, o.until])
        .chain(turn_start(rotation, next_turn))
        .filter(|moment| *moment > after)
        .min()
}

/// Counts shifts from zero. Empty before the first one.
fn turn_at(rotation: &Rotation, at: DateTime<Utc>) -> Option<u64> {
    let local = at.with_timezone(&rotation.time_zone).date_naive();
    let days = (local - rotation.starts_on).num_days();
    let guess = days.div_euclid(i64::from(rotation.shift_days.max(1)));
    // On the day of a handoff the guess can be one too high.
    [guess, guess - 1]
        .into_iter()
        .filter_map(|turn| u64::try_from(turn).ok())
        .find(|turn| turn_start(rotation, *turn).is_some_and(|start| start <= at))
}

fn turn_start(rotation: &Rotation, turn: u64) -> Option<DateTime<Utc>> {
    let days = turn.checked_mul(u64::from(rotation.shift_days.max(1)))?;
    let day = rotation.starts_on.checked_add_days(Days::new(days))?;
    first_instant(rotation.time_zone, day.and_time(rotation.handoff_time))
}

/// A local time can happen twice, then the first one counts. It can also be
/// skipped when the clock goes forward, then the first moment after it counts.
fn first_instant(zone: Tz, local: NaiveDateTime) -> Option<DateTime<Utc>> {
    // No zone has ever skipped more than a day.
    (0..=24 * 60).find_map(|minutes| {
        let local = local.checked_add_signed(TimeDelta::minutes(minutes))?;
        zone.from_local_datetime(&local)
            .earliest()
            .map(|moment| moment.to_utc())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    fn weekly(people: &[&str]) -> Rotation {
        Rotation {
            name: "Payments".to_owned(),
            time_zone: Tz::Europe__Amsterdam,
            starts_on: "2027-01-04".parse().unwrap(),
            handoff_time: "09:00:00".parse().unwrap(),
            shift_days: 7,
            people: people.iter().map(|p| (*p).to_owned()).collect(),
        }
    }

    fn takes_over(person: &str, from: &str, until: &str) -> Override {
        Override {
            person: person.to_owned(),
            from: utc(from),
            until: utc(until),
        }
    }

    fn shift(person: &str, until: &str) -> Option<Shift> {
        Some(Shift {
            person: person.to_owned(),
            until: Some(utc(until)),
        })
    }

    #[test]
    fn nobody_is_on_call_before_the_first_shift() {
        let rotation = weekly(&["noor", "eva"]);
        assert_eq!(on_call(&rotation, &[], utc("2027-01-04T07:59:59Z")), None);
    }

    #[test]
    fn people_take_turns() {
        let rotation = weekly(&["noor", "eva"]);
        let at = |text| on_call(&rotation, &[], utc(text));
        assert_eq!(
            at("2027-01-04T08:00:00Z"),
            shift("noor", "2027-01-11T08:00:00Z")
        );
        assert_eq!(
            at("2027-01-11T07:59:59Z"),
            shift("noor", "2027-01-11T08:00:00Z")
        );
        assert_eq!(
            at("2027-01-11T08:00:00Z"),
            shift("eva", "2027-01-18T08:00:00Z")
        );
        assert_eq!(
            at("2027-01-18T08:00:00Z"),
            shift("noor", "2027-01-25T08:00:00Z")
        );
    }

    #[test]
    fn the_handoff_stays_at_nine_when_the_clock_changes() {
        let rotation = weekly(&["noor", "eva"]);
        // Summer time starts on 28 March 2027, so 09:00 moves from 08:00 to 07:00 UTC.
        let at = |text| on_call(&rotation, &[], utc(text)).unwrap();
        assert_eq!(
            at("2027-03-22T08:00:00Z").until,
            Some(utc("2027-03-29T07:00:00Z"))
        );
        assert_ne!(
            at("2027-03-29T06:59:59Z").person,
            at("2027-03-29T07:00:00Z").person
        );
    }

    #[test]
    fn a_handoff_in_the_skipped_hour_happens_right_after_it() {
        let mut rotation = weekly(&["noor", "eva"]);
        rotation.starts_on = "2027-03-27".parse().unwrap();
        rotation.handoff_time = "02:30:00".parse().unwrap();
        rotation.shift_days = 1;
        // On 28 March the clock jumps from 02:00 to 03:00, which is 01:00 UTC.
        assert_eq!(
            on_call(&rotation, &[], utc("2027-03-28T00:59:00Z")),
            shift("noor", "2027-03-28T01:00:00Z")
        );
        assert_eq!(
            on_call(&rotation, &[], utc("2027-03-28T01:00:00Z")),
            shift("eva", "2027-03-29T00:30:00Z")
        );
    }

    #[test]
    fn a_handoff_in_the_repeated_hour_happens_once() {
        let mut rotation = weekly(&["noor", "eva"]);
        rotation.starts_on = "2027-10-30".parse().unwrap();
        rotation.handoff_time = "02:30:00".parse().unwrap();
        rotation.shift_days = 1;
        // On 31 October 02:30 happens at 00:30 and again at 01:30 UTC.
        let at = |text| on_call(&rotation, &[], utc(text)).unwrap().person;
        assert_eq!(at("2027-10-31T00:29:00Z"), "noor");
        assert_eq!(at("2027-10-31T00:30:00Z"), "eva");
        assert_eq!(at("2027-10-31T01:15:00Z"), "eva");
        assert_eq!(at("2027-10-31T01:30:00Z"), "eva");
    }

    #[test]
    fn someone_is_always_on_call_after_the_start() {
        for zone in [
            Tz::Europe__Amsterdam,
            Tz::America__New_York,
            Tz::Pacific__Apia,
        ] {
            let mut rotation = weekly(&["noor", "eva", "sam"]);
            rotation.time_zone = zone;
            rotation.shift_days = 1;
            rotation.handoff_time = "00:30:00".parse().unwrap();
            let mut at = utc("2027-01-06T00:00:00Z");
            for _ in 0..366 * 24 {
                let shift = on_call(&rotation, &[], at).unwrap();
                let until = shift.until.unwrap();
                assert!(
                    until > at && until <= at + TimeDelta::hours(25),
                    "{zone} {at}"
                );
                at += TimeDelta::hours(1);
            }
        }
    }

    #[test]
    fn one_person_alone_has_no_end() {
        let shift = on_call(&weekly(&["noor"]), &[], utc("2027-01-05T00:00:00Z")).unwrap();
        assert_eq!(shift.until, None);
    }

    #[test]
    fn an_empty_rotation_has_nobody() {
        assert_eq!(
            on_call(&weekly(&[]), &[], utc("2027-01-05T00:00:00Z")),
            None
        );
    }

    #[test]
    fn an_override_replaces_the_rotation_for_a_while() {
        let rotation = weekly(&["noor", "eva"]);
        let overrides = [takes_over(
            "sam",
            "2027-01-05T18:00:00Z",
            "2027-01-06T08:00:00Z",
        )];
        let at = |text| on_call(&rotation, &overrides, utc(text));
        assert_eq!(
            at("2027-01-05T17:00:00Z"),
            shift("noor", "2027-01-05T18:00:00Z")
        );
        assert_eq!(
            at("2027-01-05T18:00:00Z"),
            shift("sam", "2027-01-06T08:00:00Z")
        );
        assert_eq!(
            at("2027-01-06T08:00:00Z"),
            shift("noor", "2027-01-11T08:00:00Z")
        );
    }

    #[test]
    fn the_last_override_wins() {
        let overrides = [
            takes_over("sam", "2027-01-05T00:00:00Z", "2027-01-07T00:00:00Z"),
            takes_over("eva", "2027-01-06T00:00:00Z", "2027-01-08T00:00:00Z"),
        ];
        let rotation = weekly(&["noor", "eva"]);
        let at = |text| on_call(&rotation, &overrides, utc(text));
        assert_eq!(
            at("2027-01-05T12:00:00Z"),
            shift("sam", "2027-01-06T00:00:00Z")
        );
        assert_eq!(
            at("2027-01-06T12:00:00Z"),
            shift("eva", "2027-01-08T00:00:00Z")
        );
    }

    #[test]
    fn back_to_back_shifts_of_one_person_count_as_one() {
        let rotation = weekly(&["noor", "eva"]);
        let overrides = [takes_over(
            "noor",
            "2027-01-11T08:00:00Z",
            "2027-01-12T08:00:00Z",
        )];
        assert_eq!(
            on_call(&rotation, &overrides, utc("2027-01-05T00:00:00Z")),
            shift("noor", "2027-01-12T08:00:00Z")
        );
    }
}
