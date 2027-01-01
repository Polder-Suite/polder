//! What On-call forgets when an account or organisation is deleted.

use polder_core::erasure::{Erasing, Erasure, Renamed};
use sqlx::PgConnection;

pub(crate) const ERASURE: Erasure = Erasure {
    organisation,
    person,
};

fn organisation<'a>(connection: &'a mut PgConnection, id: &'a str) -> Erasing<'a> {
    Box::pin(async move {
        // In an order that leaves nothing pointing to what is gone.
        for statement in [
            "DELETE FROM pages WHERE organisation_id = $1",
            "DELETE FROM alert_timeline WHERE alert_id IN
                (SELECT id FROM alerts WHERE organisation_id = $1)",
            "DELETE FROM events WHERE organisation_id = $1",
            "DELETE FROM incident_timeline WHERE organisation_id = $1",
            "DELETE FROM incident_roles WHERE organisation_id = $1",
            "DELETE FROM incident_follow_ups WHERE organisation_id = $1",
            "DELETE FROM incidents WHERE organisation_id = $1",
            "DELETE FROM incident_numbers WHERE organisation_id = $1",
            "DELETE FROM alerts WHERE organisation_id = $1",
            "DELETE FROM service_policies WHERE organisation_id = $1",
            "DELETE FROM escalation_policies WHERE organisation_id = $1",
            "DELETE FROM overrides WHERE organisation_id = $1",
            "DELETE FROM schedules WHERE organisation_id = $1",
        ] {
            sqlx::query(statement)
                .bind(id)
                .execute(&mut *connection)
                .await?;
        }
        Ok(())
    })
}

fn person<'a>(connection: &'a mut PgConnection, renamed: &'a Renamed) -> Erasing<'a> {
    Box::pin(async move {
        // Their place in a rotation or a policy stays, so that nobody else's turn moves.
        // Nobody is paged for them, see `worker`.
        for statement in [
            "UPDATE schedules SET rotation = rename_person(rotation, $2, $3)
             WHERE organisation_id = $1",
            "UPDATE escalation_policies SET steps = rename_person(steps, $2, $3)
             WHERE organisation_id = $1",
            "UPDATE alerts SET steps = rename_person(steps, $2, $3) WHERE organisation_id = $1",
            "UPDATE alert_timeline t SET
                 person_key = CASE WHEN t.person_key = $2 THEN $3 ELSE t.person_key END,
                 details = rename_person(t.details, $2, $3)
             FROM alerts a WHERE a.id = t.alert_id AND a.organisation_id = $1",
            "UPDATE incident_timeline SET
                 person_key = CASE WHEN person_key = $2 THEN $3 ELSE person_key END,
                 details = rename_person(details, $2, $3)
             WHERE organisation_id = $1
               AND (person_key = $2 OR position(to_jsonb($2::text)::text IN details::text) > 0)",
        ] {
            sqlx::query(statement)
                .bind(&renamed.organisation_id)
                .bind(&renamed.old_key)
                .bind(&renamed.new_key)
                .execute(&mut *connection)
                .await?;
        }
        Ok(())
    })
}
