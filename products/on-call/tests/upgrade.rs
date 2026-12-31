//! An installation from before organisations keeps its data.
#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_on_call::PRODUCT;
use polder_testing::{Api, OLD_TOKEN, assert_organisation_kept, before_organisations};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn read(api: &Api, path: &str) -> Value {
    let answer = api.send(OLD_TOKEN, "GET", path, &[], Value::Null).await;
    assert_eq!(answer.status, StatusCode::OK, "{path}: {}", answer.body);
    answer.body
}

#[sqlx::test(migrations = false)]
async fn what_was_there_before_organisations_stays_and_works(pool: PgPool) {
    before_organisations(
        &pool,
        &PRODUCT,
        1002,
        r#"INSERT INTO schedules (workspace_id, id, rotation) VALUES ('wsp_old', 'primary',
             '{"name": "Primary", "time_zone": "Europe/Amsterdam", "starts_on": "2027-01-04",
               "handoff_time": "09:00:00", "shift_days": 7, "people": ["noor"]}');
         INSERT INTO overrides (id, workspace_id, schedule_id, person_key, starts_at, ends_at)
             VALUES ('ovr_old', 'wsp_old', 'primary', 'noor', now(), now() + interval '1 day');
         INSERT INTO escalation_policies (workspace_id, id, name, steps, is_default)
             VALUES ('wsp_old', 'default', 'Everyone',
             '[{"after_minutes": 0, "schedule": "primary", "notify": ["push"]}]', true);
         INSERT INTO service_policies VALUES ('wsp_old', 'checkout-api', 'default');
         INSERT INTO alerts (id, workspace_id, service, dedup_key, status, severity, title,
             details, links, triggered_at, steps, steps_start_at)
             VALUES ('alr_old', 'wsp_old', 'checkout-api', 'errors', 'triggered', 2, 'Errors',
             '{}', '{}', now(), '[]', now());
         INSERT INTO alerts (id, workspace_id, service, dedup_key, status, severity, title,
             details, links, triggered_at, steps, steps_start_at)
             VALUES ('alr_handled', 'wsp_old', 'search', 'slow', 'triggered', 2, 'Slow',
             '{}', '{}', now(),
             '[{"after_minutes": 0, "person": "noor", "notify": ["push"]}]', now());
         INSERT INTO alert_timeline (alert_id, at, kind, details)
             VALUES ('alr_old', now(), 'triggered', '{}');
         INSERT INTO events (id, workspace_id, token_id, received_at, event, result, alert_id)
             VALUES ('evt_old', 'wsp_old', 'tok_old', now(), '{}', 'created', 'alr_old');
         INSERT INTO pages (id, workspace_id, alert_id, step, person_key, notify, created_at)
             VALUES ('pge_old', 'wsp_old', 'alr_old', 0, 'noor', '["push"]', now());
         INSERT INTO incident_numbers VALUES ('wsp_old', 2);
         INSERT INTO incidents (workspace_id, number, title, severity, status, services,
             declared_at, declared_by, declared_actor)
             VALUES ('wsp_old', 1, 'Shop is down', 1, 'investigating', '{checkout-api}', now(),
             'noor', 'person');
         INSERT INTO incidents (workspace_id, number, title, severity, status, services,
             from_alert, declared_at, declared_by, declared_actor, resolved_at)
             VALUES ('wsp_old', 2, 'Search is slow', 3, 'resolved', '{search}', 'alr_handled',
             now(), 'noor', 'person', now());
         INSERT INTO incident_roles VALUES ('wsp_old', 1, 'lead', 'noor');
         INSERT INTO incident_follow_ups (workspace_id, incident_number, number, text, created_at)
             VALUES ('wsp_old', 1, 1, 'Add an alert', now());
         INSERT INTO incident_timeline (id, workspace_id, incident_number, at, kind, person_key,
             actor, details)
             VALUES ('tml_old', 'wsp_old', 1, now(), 'declared', 'noor', 'person', '{}');"#,
    )
    .await;

    let api = Api::new(&PRODUCT, pool).await;
    assert_organisation_kept(&PRODUCT, &api).await;
    let schedules = read(&api, "/v1/schedules").await;
    assert_eq!(schedules["items"][0]["id"], "primary");
    let policies = read(&api, "/v1/escalation-policies").await;
    assert_eq!(policies["items"][0]["services"], json!(["checkout-api"]));
    assert_eq!(read(&api, "/v1/alerts/alr_old").await["title"], "Errors");
    let incident = read(&api, "/v1/incidents/INC-1").await;
    assert_eq!(incident["title"], "Shop is down");

    // All of it is in general. What no policy handled has no workspace.
    assert_eq!(schedules["items"][0]["workspace"], "general");
    assert_eq!(policies["items"][0]["workspace"], "general");
    assert_eq!(incident["workspace"], Value::Null);
    assert_eq!(
        read(&api, "/v1/alerts/alr_old").await["workspace"],
        Value::Null
    );
    for path in ["/v1/alerts/alr_handled", "/v1/incidents/INC-2"] {
        assert_eq!(read(&api, path).await["workspace"], "general", "{path}");
    }

    // The numbers go on where they were.
    let body = json!({ "title": "Again", "severity": 2 });
    let made = api
        .send(OLD_TOKEN, "POST", "/v1/incidents", &[], body)
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["key"], "INC-3");
}
