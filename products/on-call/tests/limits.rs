//! Text that people send has an end.
#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use polder_on_call::PRODUCT;
use polder_testing::Api;
use serde_json::{Value, json};
use sqlx::PgPool;

const SCHEDULE: &str = "/v1/schedules/payments";
const POLICY: &str = "/v1/escalation-policies/default";

/// What is sent to both paths, with this name.
fn named(name: &str) -> [(&'static str, Value); 2] {
    let schedule = json!({
        "name": name, "time_zone": "Europe/Amsterdam", "starts_on": "2027-01-04",
        "handoff_time": "09:00", "shift_days": 7, "people": ["noor"],
    });
    let steps = json!([{ "after_minutes": 0, "person": "noor", "notify": ["push"] }]);
    let policy = json!({ "name": name, "steps": steps });
    [(SCHEDULE, schedule), (POLICY, policy)]
}

#[sqlx::test(migrations = false)]
async fn a_schedule_and_a_policy_have_a_name_that_fits(pool: PgPool) {
    let api = Api::new(&PRODUCT, pool).await;
    let longest = "é".repeat(100);
    for (path, body) in named(&format!("  {longest} ")) {
        let answer = api.put(path, body).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}: {}", answer.body);
        assert_eq!(answer.body["name"], longest, "{path}");
    }
    for name in [String::new(), "  ".to_owned(), "é".repeat(101)] {
        for (path, body) in named(&name) {
            let answer = api.put(path, body).await;
            assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{path} {name:?}");
            assert_eq!(answer.body["code"], "invalid_request");
            assert_eq!(answer.body["title"], "The name is empty or too long");
            assert_eq!(api.get(path).await.body["name"], longest, "{path}");
        }
    }
    // The database refuses it too, for code that forgets to ask.
    for sql in [
        "UPDATE schedules SET rotation = jsonb_set(rotation, '{name}', to_jsonb(repeat('x', 101)))",
        "UPDATE schedules SET rotation = jsonb_set(rotation, '{name}', '\"\"')",
        "UPDATE escalation_policies SET name = repeat('x', 101)",
        "UPDATE escalation_policies SET name = ''",
    ] {
        assert!(sqlx::query(sql).execute(&api.pool).await.is_err(), "{sql}");
    }
}

#[sqlx::test(migrations = false)]
async fn names_from_before_the_limit_are_made_to_fit(pool: PgPool) {
    let api = Api::new(&PRODUCT, pool).await;
    sqlx::raw_sql(
        r#"ALTER TABLE schedules DROP CONSTRAINT schedules_name_length;
        ALTER TABLE escalation_policies DROP CONSTRAINT escalation_policies_name_length;
        INSERT INTO workspaces (id, organisation_id, key, name)
            VALUES ('wsk_limits', 'org_1', 'limits', 'Limits');
        CREATE TEMP TABLE names (id text, name text);
        INSERT INTO names VALUES ('empty', ''), ('fits', 'Payments'), ('long', repeat('é', 5000)),
            ('space', repeat('a', 99) || ' ' || repeat('b', 50)), ('spaces', repeat(' ', 300));
        INSERT INTO schedules (organisation_id, id, workspace_id, rotation)
            SELECT 'org_1', id, 'wsk_limits', jsonb_build_object('name', name,
                'time_zone', 'Europe/Amsterdam', 'starts_on', '2027-01-04',
                'handoff_time', '09:00:00', 'shift_days', 7, 'people', '["noor"]'::jsonb)
            FROM names;
        INSERT INTO escalation_policies (organisation_id, id, workspace_id, name, steps, is_default)
            SELECT 'org_1', id, 'wsk_limits', name, '[]', false FROM names;
        DROP TABLE names;"#,
    )
    .execute(&api.pool)
    .await
    .unwrap();
    sqlx::raw_sql(include_str!("../migrations/1008_name_limits.sql"))
        .execute(&api.pool)
        .await
        .unwrap();

    let expected = [
        "empty".to_owned(),
        "Payments".to_owned(),
        "é".repeat(100),
        "a".repeat(99),
        "spaces".to_owned(),
    ];
    for path in ["/v1/schedules", "/v1/escalation-policies"] {
        let answer = api.get(path).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}: {}", answer.body);
        let names: Vec<&str> = answer.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, expected, "{path}");
    }
    // The rest of a rotation stays as it was.
    let schedule = api.get("/v1/schedules/long").await;
    assert_eq!(schedule.body["people"], json!(["noor"]));
    assert_eq!(schedule.body["shift_days"], 7);
}
