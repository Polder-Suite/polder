//! Deleting an account or an organisation, in On-call.
#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use chrono::{TimeDelta, Utc};
use polder_on_call::{PRODUCT, worker::tick};
use polder_testing::{Api, LEAVER};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn ok(api: &Api, token: &str, method: &str, path: &str, body: Value) -> Value {
    let answer = api.send(token, method, path, &[], body).await;
    assert!(answer.status.is_success(), "{path}: {}", answer.body);
    answer.body
}

async fn trigger(api: &Api, dedup_key: &str) -> String {
    let event = json!({
        "action": "trigger",
        "service": "checkout-api",
        "dedup_key": dedup_key,
        "severity": 1,
        "title": "Payment error rate above 5%",
    });
    let answer = api.post(&api.service, "/v1/events", event).await;
    assert_eq!(answer.status, StatusCode::ACCEPTED, "{}", answer.body);
    answer.body["alert_id"].as_str().unwrap().to_owned()
}

async fn tick_after(api: &Api, minutes: i64) {
    // A little extra, because the alert starts just after the test does.
    let now = Utc::now() + TimeDelta::minutes(minutes) + TimeDelta::seconds(10);
    tick(&api.pool, now).await.unwrap();
}

async fn paged(api: &Api, alert: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT person_key FROM pages WHERE alert_id = $1 ORDER BY step")
        .bind(alert)
        .fetch_all(&api.pool)
        .await
        .unwrap()
}

/// A rotation of Luuk alone that is paged first and Noor after five minutes, an
/// acknowledged alert and an incident that both worked on. Returns a token of Luuk.
async fn on_call(pool: PgPool) -> (Api, String) {
    let api = Api::new(&PRODUCT, pool).await;
    let luuk = api.add_leaver(&PRODUCT).await;
    let rotation = json!({
        "name": "Payments",
        "time_zone": "Europe/Amsterdam",
        "starts_on": "2026-01-05",
        "handoff_time": "09:00:00",
        "shift_days": 7,
        "people": ["luuk"],
    });
    ok(&api, &api.noor, "PUT", "/v1/schedules/payments", rotation).await;
    let taken = json!({
        "person": "luuk",
        "from": Utc::now() - TimeDelta::days(1),
        "until": Utc::now() + TimeDelta::days(1),
    });
    let path = "/v1/schedules/payments/overrides";
    ok(&api, &luuk, "POST", path, taken).await;
    let steps = json!([
        { "after_minutes": 0, "schedule": "payments", "notify": ["push"] },
        { "after_minutes": 5, "person": "luuk", "notify": ["call"] },
        { "after_minutes": 10, "person": "noor", "notify": ["call"] },
    ]);
    let policy = json!({ "name": "Default", "default": true, "steps": steps });
    ok(
        &api,
        &api.noor,
        "PUT",
        "/v1/escalation-policies/default",
        policy,
    )
    .await;

    let alert = trigger(&api, "first").await;
    tick_after(&api, 0).await;
    assert_eq!(paged(&api, &alert).await, ["luuk"]);
    let acknowledge = format!("/v1/alerts/{alert}/acknowledge");
    ok(&api, &luuk, "POST", &acknowledge, json!({})).await;

    let incident = json!({ "title": "Checkout failing", "severity": 2, "from_alert": alert });
    ok(&api, &luuk, "POST", "/v1/incidents", incident).await;
    let role = json!({ "person": "noor" });
    ok(
        &api,
        &luuk,
        "PUT",
        "/v1/incidents/INC-1/roles/communication",
        role,
    )
    .await;
    let role = json!({ "person": "luuk" });
    ok(
        &api,
        &api.noor,
        "PUT",
        "/v1/incidents/INC-1/roles/investigator",
        role,
    )
    .await;
    let update = json!({ "text": "Rolled back", "status": "monitoring" });
    ok(&api, &luuk, "POST", "/v1/incidents/INC-1/updates", update).await;
    let follow_up = json!({ "text": "Add a test" });
    let made = ok(
        &api,
        &luuk,
        "POST",
        "/v1/incidents/INC-1/follow-ups",
        follow_up,
    )
    .await;
    let done = format!("/v1/incidents/INC-1/follow-ups/{}/done", made["id"]);
    ok(&api, &luuk, "POST", &done, json!({})).await;
    (api, luuk)
}

#[sqlx::test(migrations = false)]
async fn incidents_stay_and_nobody_is_paged_for_the_one_who_left(pool: PgPool) {
    let (api, _) = on_call(pool).await;
    // Still running, so it copied the steps.
    let running = trigger(&api, "second").await;
    api.delete_account(&PRODUCT, LEAVER).await;

    assert_eq!(api.naming_the_leaver(&[]).await, []);
    let incident = api.get("/v1/incidents/INC-1").await.body;
    assert_eq!(incident["lead"], "deleted-person", "{incident}");
    let timeline = api.get("/v1/incidents/INC-1/timeline").await.body;
    assert!(
        timeline["items"].as_array().unwrap().len() > 4,
        "{timeline}"
    );
    let schedule = api.get("/v1/schedules/payments").await.body;
    assert_eq!(schedule["people"], json!(["deleted-person"]), "{schedule}");
    let postmortem = api.get("/v1/incidents/INC-1/postmortem").await.body;
    let markdown = postmortem["markdown"].as_str().unwrap();
    assert!(markdown.contains("Deleted person"), "{markdown}");

    // Their override, their turn and their own step all pass on right away.
    tick_after(&api, 0).await;
    assert_eq!(paged(&api, &running).await, ["noor"]);
    let new = trigger(&api, "third").await;
    tick_after(&api, 0).await;
    assert_eq!(paged(&api, &new).await, ["noor"]);
}

#[sqlx::test(migrations = false)]
async fn a_deleted_organisation_leaves_nothing(pool: PgPool) {
    let (api, _) = on_call(pool).await;
    let before = api.rows().await;
    api.delete_organisation(&PRODUCT, "org_1").await;
    let after = api.rows().await;
    assert!(after.is_subset(&before));
    assert_eq!(polder_testing::naming(after.clone(), &["org_1"], &[]), []);
    assert!(polder_testing::naming(after, &["org_2"], &[]).len() > 2);
    // The permanent tables are permanent again.
    let refused = sqlx::query("TRUNCATE incident_timeline CASCADE")
        .execute(&api.pool)
        .await;
    assert!(refused.is_err());
}
