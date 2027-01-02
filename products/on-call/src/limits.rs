//! What an organisation can have in On-call when limits are on.

use polder_core::limits::Limit;

/// No trigger checks the two on events, because an event for an alert that is open is never
/// refused.
pub(crate) const EVENTS_A_DAY: Limit = Limit::new("events_a_day", 10_000, "events a day", "events")
    .only("t.received_at >= date_trunc('day', now(), 'UTC')")
    .a_day();
pub(crate) const EVENTS_A_MINUTE: Limit = Limit::new(
    "events_a_minute",
    300,
    "events a minute from one token",
    "events",
)
.for_each(&["token_id"])
.only("t.received_at > now() - interval '1 minute'")
.a_minute();

const INCIDENT: &[&str] = &["organisation_id", "incident_number"];

pub(crate) const LIMITS: &[Limit] = &[
    EVENTS_A_DAY,
    EVENTS_A_MINUTE,
    Limit::new("schedules", 50, "schedules", "schedules"),
    Limit::new("policies", 50, "escalation policies", "escalation_policies"),
    Limit::new(
        "overrides",
        200,
        "overrides on one schedule that have not ended",
        "overrides",
    )
    .for_each(&["organisation_id", "schedule_id"])
    .only("t.ends_at > now()"),
    Limit::new("incidents", 2_000, "incidents", "incidents"),
    // An update with a new status always works, so that an incident can be resolved.
    Limit::new(
        "incident_updates",
        500,
        "updates on one incident",
        "incident_timeline",
    )
    .for_each(INCIDENT)
    .only("t.kind = 'update' AND t.details ->> 'status' IS NULL"),
    Limit::new(
        "follow_ups",
        500,
        "follow-ups on one incident",
        "incident_follow_ups",
    )
    .for_each(INCIDENT),
];
