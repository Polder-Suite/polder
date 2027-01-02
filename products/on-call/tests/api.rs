#![allow(clippy::unwrap_used)]

use std::ops::Deref;

use axum::http::StatusCode;
use chrono::{TimeDelta, Utc};
use polder_core::auth::ActorKind;
use polder_on_call::{
    PRODUCT,
    worker::{self, tick},
};
use polder_testing::{service_token, token};
use serde_json::{Value, json};
use sqlx::PgPool;

struct Api(polder_testing::Api);

impl Deref for Api {
    type Target = polder_testing::Api;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Api {
    async fn new(pool: PgPool) -> Self {
        Self(polder_testing::Api::new(&PRODUCT, pool).await)
    }

    /// Noor first, Eva after five minutes. Handles every service.
    async fn add_policy(&self) {
        let steps = json!([
            { "after_minutes": 0, "person": "noor", "notify": ["push"] },
            { "after_minutes": 5, "person": "eva", "notify": ["push", "call"] },
        ]);
        let policy = json!({ "name": "Default", "default": true, "steps": steps });
        let answer = self.put("/v1/escalation-policies/default", policy).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    }

    async fn trigger(&self) -> String {
        let answer = self.post(&self.service, "/v1/events", event()).await;
        assert_eq!(answer.status, StatusCode::ACCEPTED, "{}", answer.body);
        answer.body["alert_id"].as_str().unwrap().to_owned()
    }

    async fn paged(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT person_key FROM pages ORDER BY created_at, step")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    async fn tick(&self, minutes: i64) {
        // A little extra, because the alert starts just after the test does.
        let now = Utc::now() + TimeDelta::minutes(minutes) + TimeDelta::seconds(10);
        tick(&self.pool, now).await.unwrap();
    }
}

fn event() -> Value {
    json!({
        "action": "trigger",
        "service": "checkout-api",
        "dedup_key": "error-rate",
        "severity": 2,
        "title": "Payment error rate above 5%",
        "details": { "value": "12.4%" },
        "links": ["https://grafana.acme.example/d/checkout"],
    })
}

fn weekly(people: &[&str]) -> Value {
    json!({
        "name": "Payments",
        "time_zone": "Europe/Amsterdam",
        "starts_on": "2027-01-04",
        "handoff_time": "09:00",
        "shift_days": 7,
        "people": people,
    })
}

#[sqlx::test(migrations = false)]
async fn a_request_without_a_valid_token_is_refused(pool: PgPool) {
    let api = Api::new(pool).await;
    for path in ["/v1/alerts/alr_1/acknowledge", "/mcp", "/v1/events"] {
        let answer = api.post("wrong", path, event()).await;
        assert_eq!(answer.status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(answer.body["code"], "unauthorized");
        assert_eq!(answer.headers["content-type"], "application/problem+json");
    }
    sqlx::query("UPDATE tokens SET revoked_at = now()")
        .execute(&api.pool)
        .await
        .unwrap();
    assert_eq!(api.get("/v1/alerts").await.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = false)]
async fn a_token_needs_the_permission(pool: PgPool) {
    let api = Api::new(pool).await;
    let limited = token(
        &api.pool,
        "org_1",
        ActorKind::Service,
        None,
        &["alerts:read"],
    )
    .await;
    let answer = api.post(&limited, "/v1/events", event()).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(answer.body["code"], "missing_permission");
    let (is_error, body) = api
        .tool(&limited, "who_is_on_call", json!({ "service": "x" }))
        .await;
    assert!(is_error);
    assert_eq!(body["code"], "missing_permission");
}

#[sqlx::test(migrations = false)]
async fn a_organisation_cannot_see_or_change_another(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let id = api.trigger().await;
    let other = token(
        &api.pool,
        "org_2",
        ActorKind::Person,
        Some("noor"),
        PRODUCT.permissions,
    )
    .await;
    let list = api
        .send(&other, "GET", "/v1/alerts", &[], Value::Null)
        .await;
    assert_eq!(list.body["items"], json!([]));
    for action in ["acknowledge", "resolve", "escalate"] {
        let path = format!("/v1/alerts/{id}/{action}");
        let answer = api.post(&other, &path, Value::Null).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{action}");
    }
    let (is_error, _) = api
        .tool(&other, "get_details", json!({ "alert_id": id }))
        .await;
    assert!(is_error);
    // The same dedup key in the other organisation is a different alert.
    let answer = api.post(&other, "/v1/events", event()).await;
    assert_eq!(answer.body["result"], "created");
}

#[sqlx::test(migrations = false)]
async fn repeated_events_join_one_alert(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let id = api.trigger().await;
    let mut worse = event();
    worse["severity"] = json!(1);
    let answer = api.post(&api.service, "/v1/events", worse).await;
    assert_eq!(answer.body["result"], "merged");
    assert_eq!(answer.body["alert_id"], json!(id));
    let alert = api.get(&format!("/v1/alerts/{id}")).await.body;
    assert_eq!(alert["event_count"], 2);
    assert_eq!(alert["severity"], 1);

    // The same key for another service is another problem.
    let mut other = event();
    other["service"] = json!("search");
    let answer = api.post(&api.service, "/v1/events", other).await;
    assert_eq!(answer.body["result"], "created");

    // After it is resolved, the key opens a new alert.
    let resolve =
        json!({ "action": "resolve", "service": "checkout-api", "dedup_key": "error-rate" });
    let answer = api.post(&api.service, "/v1/events", resolve.clone()).await;
    assert_eq!(answer.body["result"], "resolved");
    let answer = api.post(&api.service, "/v1/events", resolve).await;
    assert_eq!(answer.body["result"], "ignored");
    assert_ne!(api.trigger().await, id);
}

#[sqlx::test(migrations = false)]
async fn simultaneous_events_open_one_alert(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let send = || api.post(&api.service, "/v1/events", event());
    let (a, b, c, d) = tokio::join!(send(), send(), send(), send());
    let created = [&a, &b, &c, &d]
        .iter()
        .filter(|answer| answer.body["result"] == "created")
        .count();
    assert_eq!(created, 1);
    let list = api.get("/v1/alerts").await.body;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["items"][0]["event_count"], 4);
}

#[sqlx::test(migrations = false)]
async fn a_sloppy_event_still_opens_an_alert(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let sloppy = json!({
        "action": "trigger",
        "service": " Unknown Service ",
        "severity": 99,
        "title": "Bad\u{0}title",
        "details": { "a\u{0}b": ["c\u{0}d"] },
        "something_else": true,
    });
    let answer = api.post(&api.service, "/v1/events", sloppy).await;
    assert_eq!(answer.status, StatusCode::ACCEPTED, "{}", answer.body);
    let id = answer.body["alert_id"].as_str().unwrap();
    let alert = api.get(&format!("/v1/alerts/{id}")).await.body;
    assert_eq!(alert["service"], "Unknown Service");
    assert_eq!(alert["severity"], 4);
    assert_eq!(alert["title"], "Badtitle");
    assert_eq!(alert["details"], json!({ "ab": ["cd"] }));
    api.tick(0).await;
    assert_eq!(api.paged().await, ["noor"]);
}

#[sqlx::test(migrations = false)]
async fn without_a_policy_the_alert_is_kept_with_a_warning(pool: PgPool) {
    let api = Api::new(pool).await;
    let answer = api.post(&api.service, "/v1/events", event()).await;
    assert_eq!(answer.status, StatusCode::ACCEPTED);
    assert!(answer.body["warning"].is_string());
    let answer = api.get("/v1/on-call?service=checkout-api").await;
    assert_eq!(answer.body["code"], "no_policy");
}

#[sqlx::test(migrations = false)]
async fn an_event_that_makes_no_sense_is_refused(pool: PgPool) {
    let api = Api::new(pool).await;
    for body in [
        json!({ "action": "trigger" }),
        json!({ "action": "trigger", "service": " " }),
        json!({ "action": "resolve", "service": "checkout-api" }),
        json!({ "action": "explode", "service": "checkout-api" }),
    ] {
        let answer = api.post(&api.service, "/v1/events", body).await;
        assert!(answer.status.is_client_error());
        assert!(answer.body["fix"].is_string());
    }
}

#[sqlx::test(migrations = false)]
async fn people_are_paged_in_order_until_someone_takes_the_alert(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let id = api.trigger().await;
    api.tick(0).await;
    api.tick(4).await;
    assert_eq!(api.paged().await, ["noor"]);
    api.tick(5).await;
    api.tick(60).await;
    assert_eq!(api.paged().await, ["noor", "eva"]);
    let timeline = api.get(&format!("/v1/alerts/{id}/timeline")).await.body;
    let kinds: Vec<&Value> = timeline["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["kind"])
        .collect();
    assert_eq!(kinds, ["triggered", "page_queued", "page_queued"]);
}

#[sqlx::test(migrations = false)]
async fn taking_or_resolving_an_alert_stops_the_paging(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    for action in ["acknowledge", "resolve"] {
        let before = api.paged().await.len();
        let id = api.trigger().await;
        api.tick(0).await;
        let path = format!("/v1/alerts/{id}/{action}");
        assert_eq!(
            api.post(&api.noor, &path, Value::Null).await.status,
            StatusCode::OK
        );
        api.tick(60).await;
        assert_eq!(api.paged().await.len(), before + 1, "{action}");
        api.post(&api.noor, &format!("/v1/alerts/{id}/resolve"), Value::Null)
            .await;
    }
}

#[sqlx::test(migrations = false)]
async fn two_workers_do_not_page_twice(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    api.trigger().await;
    tokio::join!(api.tick(0), api.tick(0), api.tick(0));
    assert_eq!(api.paged().await, ["noor"]);
}

#[sqlx::test(migrations = false)]
async fn the_first_to_acknowledge_gets_the_alert(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let id = api.trigger().await;
    let path = format!("/v1/alerts/{id}/acknowledge");
    let (a, b) = tokio::join!(
        api.post(&api.noor, &path, Value::Null),
        api.post(&api.eva, &path, Value::Null)
    );
    assert_eq!((a.status, b.status), (StatusCode::OK, StatusCode::OK));
    assert_eq!(a.body["acknowledged_by"], b.body["acknowledged_by"]);
    let logged: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action = 'alert.acknowledged'")
            .fetch_one(&api.pool)
            .await
            .unwrap();
    assert_eq!(logged, 1);
}

#[sqlx::test(migrations = false)]
async fn a_service_cannot_acknowledge(pool: PgPool) {
    let api = Api::new(pool).await;
    let id = api.trigger().await;
    let path = format!("/v1/alerts/{id}/acknowledge");
    let answer = api.post(&api.service, &path, Value::Null).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(answer.body["code"], "person_required");
}

#[sqlx::test(migrations = false)]
async fn escalating_pages_the_next_person_now(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let id = api.trigger().await;
    api.tick(0).await;
    let path = format!("/v1/alerts/{id}/escalate");
    let refused = api.post(&api.agent, &path, Value::Null).await;
    assert_eq!(refused.body["code"], "agent_not_allowed");
    assert_eq!(
        api.post(&api.noor, &path, Value::Null).await.status,
        StatusCode::OK
    );
    api.tick(0).await;
    assert_eq!(api.paged().await, ["noor", "eva"]);
    let answer = api.post(&api.noor, &path, Value::Null).await;
    assert_eq!(answer.body["code"], "no_more_steps");
}

#[sqlx::test(migrations = false)]
async fn who_is_on_call_follows_the_schedule_and_overrides(pool: PgPool) {
    let api = Api::new(pool).await;
    let answer = api
        .put("/v1/schedules/payments", weekly(&["noor", "eva"]))
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    let policy = json!({
        "name": "Payments",
        "services": ["checkout-api"],
        "steps": [
            { "after_minutes": 0, "schedule": "payments", "notify": ["push"] },
            { "after_minutes": 5, "person": "eva", "notify": ["call"] },
        ],
    });
    let answer = api
        .put("/v1/escalation-policies/payments", policy.clone())
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);

    let path = "/v1/on-call?service=checkout-api&at=2027-01-05T14:00:00Z";
    let step = api.get(path).await.body["steps"][0].clone();
    assert_eq!(step["person"], "noor");
    assert_eq!(step["until"], "2027-01-11T08:00:00Z");

    let swap = json!({
        "person": "eva", "from": "2027-01-05T12:00:00Z", "until": "2027-01-05T20:00:00Z",
    });
    let overrides = "/v1/schedules/payments/overrides";
    let refused = api.post(&api.agent, overrides, swap.clone()).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let answer = api.post(&api.noor, overrides, swap).await;
    assert_eq!(answer.status, StatusCode::CREATED);
    let step = api.get(path).await.body["steps"][0].clone();
    assert_eq!(step["person"], "eva");
    assert_eq!(step["until"], "2027-01-05T20:00:00Z");

    // Before the first shift the schedule has nobody.
    let early = api
        .get("/v1/on-call?service=checkout-api&at=2027-01-01T00:00:00Z")
        .await;
    assert_eq!(early.body["steps"][0]["person"], Value::Null);

    let taken = api.put("/v1/escalation-policies/second", policy).await;
    assert_eq!(taken.body["code"], "service_has_policy");
}

#[sqlx::test(migrations = false)]
async fn an_empty_schedule_passes_on_to_the_next_person(pool: PgPool) {
    let api = Api::new(pool).await;
    let mut later = weekly(&["noor"]);
    later["starts_on"] = json!("2199-01-01");
    api.put("/v1/schedules/later", later).await;
    let policy = json!({
        "name": "Default",
        "default": true,
        "steps": [
            { "after_minutes": 0, "schedule": "later", "notify": ["push"] },
            { "after_minutes": 30, "person": "eva", "notify": ["call"] },
        ],
    });
    api.put("/v1/escalation-policies/default", policy).await;
    api.trigger().await;
    api.tick(0).await;
    assert_eq!(api.paged().await, ["eva"]);
}

#[sqlx::test(migrations = false)]
async fn wrong_settings_are_refused(pool: PgPool) {
    let api = Api::new(pool).await;
    let answer = api
        .put("/v1/schedules/payments", weekly(&["noor", "ghost"]))
        .await;
    assert_eq!(answer.body["title"], "Unknown people: ghost");
    let answer = api.put("/v1/schedules/Bad%20Key", weekly(&["noor"])).await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST);
    let mut far = weekly(&["noor"]);
    far["starts_on"] = json!("+200000-01-01");
    assert!(
        api.put("/v1/schedules/far", far)
            .await
            .status
            .is_client_error()
    );
    let answer = api
        .get("/v1/on-call?service=x&at=%2B200000-01-01T00:00:00Z")
        .await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST);
    for steps in [
        json!([]),
        json!([{ "after_minutes": 0, "schedule": "ghost", "notify": ["push"] }]),
        json!([{ "after_minutes": 0, "person": "noor", "notify": [] }]),
        json!([
            { "after_minutes": 5, "person": "noor", "notify": ["push"] },
            { "after_minutes": 5, "person": "eva", "notify": ["push"] },
        ]),
    ] {
        let policy = json!({ "name": "Wrong", "steps": steps });
        let answer = api.put("/v1/escalation-policies/wrong", policy).await;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{}", answer.body);
    }
}

#[sqlx::test(migrations = false)]
async fn a_new_default_policy_replaces_the_old_one(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let steps = json!([{ "after_minutes": 0, "person": "eva", "notify": ["push"] }]);
    let policy = json!({ "name": "New", "default": true, "steps": steps });
    api.put("/v1/escalation-policies/new", policy).await;
    let old = api.get("/v1/escalation-policies/default").await;
    assert_eq!(old.body["default"], false);
    let answer = api.get("/v1/on-call?service=anything").await;
    assert_eq!(answer.body["policy"], "new");
}

#[sqlx::test(migrations = false)]
async fn nobody_overwrites_a_change_they_did_not_see(pool: PgPool) {
    let api = Api::new(pool).await;
    let path = "/v1/schedules/payments";
    let first = api.put(path, weekly(&["noor"])).await;
    let seen = first.headers["etag"].to_str().unwrap().to_owned();
    let change = |people: Value| {
        let mut body = weekly(&[]);
        body["people"] = people;
        body
    };
    let headers = [("if-match", seen.as_str())];
    let a = api
        .send(
            &api.noor,
            "PUT",
            path,
            &headers,
            change(json!(["noor", "eva"])),
        )
        .await;
    assert_eq!(a.status, StatusCode::OK);
    let b = api
        .send(&api.eva, "PUT", path, &headers, change(json!(["eva"])))
        .await;
    assert_eq!(b.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(api.get(path).await.body["people"], json!(["noor", "eva"]));
}

#[sqlx::test(migrations = false)]
async fn an_idempotency_key_returns_the_first_answer(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let mut body = event();
    body.as_object_mut().unwrap().remove("dedup_key");
    let key = [("idempotency-key", "abc")];
    let send = |body: Value| api.send(&api.service, "POST", "/v1/events", &key, body);
    let first = send(body.clone()).await;
    let again = send(body.clone()).await;
    assert_eq!(again.status, StatusCode::ACCEPTED);
    assert_eq!(first.body, again.body);
    assert_eq!(again.headers["content-type"], first.headers["content-type"]);

    let mut different = body.clone();
    different["title"] = json!("Something else");
    let answer = send(different).await;
    assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);

    // A request that never finished blocks for a minute and then runs again.
    sqlx::query("UPDATE idempotency_keys SET status = NULL, body = NULL")
        .execute(&api.pool)
        .await
        .unwrap();
    let answer = send(body.clone()).await;
    assert_eq!(answer.body["code"], "request_in_progress");
    sqlx::query("UPDATE idempotency_keys SET created_at = now() - interval '2 minutes'")
        .execute(&api.pool)
        .await
        .unwrap();
    assert_eq!(send(body).await.body["result"], "created");
}

#[sqlx::test(migrations = false)]
async fn lists_come_in_pages(pool: PgPool) {
    let api = Api::new(pool).await;
    for number in 0..5 {
        let mut body = event();
        body["dedup_key"] = json!(number.to_string());
        api.post(&api.service, "/v1/events", body).await;
    }
    let mut seen = Vec::new();
    let mut path = "/v1/alerts?status=triggered&limit=2".to_owned();
    loop {
        let page = api.get(&path).await.body;
        for item in page["items"].as_array().unwrap() {
            seen.push(item["id"].as_str().unwrap().to_owned());
        }
        match page["next_cursor"].as_str() {
            Some(cursor) => path = format!("/v1/alerts?status=triggered&limit=2&cursor={cursor}"),
            None => break,
        }
    }
    assert_eq!(seen.len(), 5);
    seen.dedup();
    assert_eq!(seen.len(), 5);
    let wrong = api.get("/v1/alerts?status=strange").await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = false)]
async fn an_agent_can_help_through_mcp(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let id = api.trigger().await;

    let hello = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {} },
    });
    let answer = api.post(&api.agent, "/mcp", hello).await.body;
    assert_eq!(answer["result"]["protocolVersion"], "2025-06-18");
    let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(
        api.post(&api.agent, "/mcp", ready).await.status,
        StatusCode::ACCEPTED
    );
    let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let answer = api.post(&api.agent, "/mcp", list.clone()).await.body;
    assert_eq!(answer["result"]["tools"].as_array().unwrap().len(), 8);

    let (_, who) = api
        .tool(
            &api.agent,
            "who_is_on_call",
            json!({ "service": "checkout-api" }),
        )
        .await;
    assert_eq!(who["steps"][0]["person"], "noor");
    let (_, open) = api.tool(&api.agent, "list_open", json!({})).await;
    // What the monitoring tool wrote is marked as outside content, and only there.
    let item = &open["items"][0];
    assert_eq!(
        item["outside_content"]["title"],
        "Payment error rate above 5%"
    );
    assert_eq!(item["title"], Value::Null);
    let (is_error, alert) = api
        .tool(&api.agent, "acknowledge_alert", json!({ "alert_id": id }))
        .await;
    assert!(!is_error);
    assert_eq!(alert["acknowledged_by"], "noor");
    let (_, details) = api
        .tool(&api.agent, "get_details", json!({ "alert_id": id }))
        .await;
    assert_eq!(details["timeline"][1]["details"]["actor"], "agent");

    let (is_error, _) = api.tool(&api.agent, "get_details", json!({})).await;
    assert!(is_error);
    let unknown = json!({
        "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "page_everyone" },
    });
    let answer = api.post(&api.agent, "/mcp", unknown).await.body;
    assert_eq!(answer["error"]["code"], -32602);
    let origin = [("origin", "https://evil.example")];
    let answer = api.send(&api.agent, "POST", "/mcp", &origin, list).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = false)]
async fn unknown_paths_and_methods_explain_themselves(pool: PgPool) {
    let api = Api::new(pool).await;
    let answer = api.get("/v1/nothing").await;
    assert_eq!(
        (answer.status, &answer.body["code"]),
        (StatusCode::NOT_FOUND, &json!("not_found"))
    );
    let answer = api.put("/v1/alerts", json!({})).await;
    assert_eq!(answer.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(answer.body["code"], "method_not_allowed");
}

#[sqlx::test(migrations = false)]
async fn schedules_are_listed_with_who_is_on_call(pool: PgPool) {
    let api = Api::new(pool).await;
    let mut started = weekly(&["noor", "eva"]);
    started["starts_on"] = json!("2020-01-06");
    api.put("/v1/schedules/payments", started).await;
    let mut later = weekly(&["noor"]);
    later["starts_on"] = json!("2199-01-01");
    api.put("/v1/schedules/later", later).await;

    let list = api.get("/v1/schedules").await.body;
    assert_eq!(list["next_cursor"], Value::Null);
    let [later, payments] = &list["items"].as_array().unwrap()[..] else {
        panic!("{list}");
    };
    assert_eq!(
        later,
        &json!({
            "id": "later",
            "workspace": "general",
            "name": "Payments",
            "time_zone": "Europe/Amsterdam",
            "shift_days": 7,
            "people": ["noor"],
            "now": null,
        })
    );
    assert!(["noor", "eva"].contains(&payments["now"]["person"].as_str().unwrap()));
    assert!(payments["now"]["until"].is_string());
}

#[sqlx::test(migrations = false)]
async fn shifts_show_overrides_until_they_are_removed(pool: PgPool) {
    let api = Api::new(pool).await;
    api.put("/v1/schedules/payments", weekly(&["noor", "eva"]))
        .await;
    let swap = json!({
        "person": "eva", "from": "2027-01-05T12:00:00Z", "until": "2027-01-05T20:00:00Z",
    });
    let answer = api
        .post(&api.noor, "/v1/schedules/payments/overrides", swap)
        .await;
    let id = answer.body["id"].as_str().unwrap().to_owned();
    let shifts =
        "/v1/schedules/payments/shifts?from=2027-01-01T00:00:00Z&until=2027-01-12T00:00:00Z";
    let turn = |person: &str, from: &str, until: &str| json!({ "person": person, "from": from, "until": until, "override_id": null });
    let mut swapped = turn("eva", "2027-01-05T12:00:00Z", "2027-01-05T20:00:00Z");
    swapped["override_id"] = json!(id);
    assert_eq!(
        api.get(shifts).await.body["items"],
        json!([
            turn("noor", "2027-01-04T08:00:00Z", "2027-01-05T12:00:00Z"),
            swapped,
            turn("noor", "2027-01-05T20:00:00Z", "2027-01-11T08:00:00Z"),
            turn("eva", "2027-01-11T08:00:00Z", "2027-01-12T00:00:00Z"),
        ])
    );

    let path = format!("/v1/schedules/payments/overrides/{id}");
    let remove = |token: &str| {
        let token = token.to_owned();
        let (api, path) = (&api, &path);
        async move { api.send(&token, "DELETE", path, &[], Value::Null).await }
    };
    assert_eq!(remove(&api.agent).await.body["code"], "agent_not_allowed");
    let wrong = format!("/v1/schedules/other/overrides/{id}");
    let answer = api
        .send(&api.noor, "DELETE", &wrong, &[], Value::Null)
        .await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND);
    assert_eq!(remove(&api.noor).await.status, StatusCode::NO_CONTENT);
    assert_eq!(remove(&api.noor).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        api.get(shifts).await.body["items"],
        json!([
            turn("noor", "2027-01-04T08:00:00Z", "2027-01-11T08:00:00Z"),
            turn("eva", "2027-01-11T08:00:00Z", "2027-01-12T00:00:00Z"),
        ])
    );
    let logged: Value =
        sqlx::query_scalar("SELECT details FROM audit_log WHERE action = 'override.removed'")
            .fetch_one(&api.pool)
            .await
            .unwrap();
    assert_eq!(logged["override"]["person"], "eva");
}

#[sqlx::test(migrations = false)]
async fn a_wrong_period_is_refused(pool: PgPool) {
    let api = Api::new(pool).await;
    api.put("/v1/schedules/payments", weekly(&["noor"])).await;
    for (query, status) in [
        ("", StatusCode::BAD_REQUEST),
        ("?from=2027-01-01T00:00:00Z", StatusCode::BAD_REQUEST),
        (
            "?from=2027-01-02T00:00:00Z&until=2027-01-02T00:00:00Z",
            StatusCode::BAD_REQUEST,
        ),
        (
            "?from=2027-01-01T00:00:00Z&until=2027-04-04T00:00:00Z",
            StatusCode::BAD_REQUEST,
        ),
        (
            "?from=2027-01-01T00:00:00Z&until=2027-04-03T00:00:00Z",
            StatusCode::OK,
        ),
    ] {
        let path = format!("/v1/schedules/payments/shifts{query}");
        assert_eq!(api.get(&path).await.status, status, "{query}");
    }
}

#[sqlx::test(migrations = false)]
async fn policies_are_listed(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    let steps = json!([{ "after_minutes": 0, "person": "eva", "notify": ["push"] }]);
    let policy = json!({ "name": "Search", "services": ["search", "ads"], "steps": steps });
    api.put("/v1/escalation-policies/search", policy).await;
    let items = api.get("/v1/escalation-policies").await.body["items"].clone();
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert_eq!(items[0]["id"], "default");
    assert_eq!(items[0]["default"], true);
    assert_eq!(items[1]["services"], json!(["ads", "search"]));
    let one = api.get("/v1/escalation-policies/search").await.body;
    assert_eq!(items[1]["steps"], one["steps"]);
    assert_eq!(items[1]["name"], "Search");
}

#[sqlx::test(migrations = false)]
async fn schedules_and_policies_stay_in_their_organisation(pool: PgPool) {
    let api = Api::new(pool).await;
    api.add_policy().await;
    api.put("/v1/schedules/payments", weekly(&["noor"])).await;
    let swap = json!({
        "person": "eva", "from": "2027-01-05T12:00:00Z", "until": "2027-01-05T20:00:00Z",
    });
    let overrides = "/v1/schedules/payments/overrides";
    let added = api.post(&api.noor, overrides, swap).await;
    let id = added.body["id"].as_str().unwrap();
    let person = Some("noor");
    let kind = ActorKind::Person;
    let other = token(&api.pool, "org_2", kind, person, PRODUCT.permissions).await;
    let limited = token(&api.pool, "org_1", kind, person, &["alerts:read"]).await;

    for path in ["/v1/schedules", "/v1/escalation-policies"] {
        let answer = api.send(&other, "GET", path, &[], Value::Null).await;
        assert_eq!(answer.body["items"], json!([]), "{path}");
    }
    let shifts =
        "/v1/schedules/payments/shifts?from=2027-01-01T00:00:00Z&until=2027-01-12T00:00:00Z";
    let remove = format!("{overrides}/{id}");
    for (method, path) in [("GET", shifts), ("DELETE", &remove)] {
        let answer = api.send(&other, method, path, &[], Value::Null).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{path}");
        let answer = api.send(&limited, method, path, &[], Value::Null).await;
        assert_eq!(answer.body["code"], "missing_permission", "{path}");
    }
    // It is still there.
    assert_eq!(api.get(shifts).await.body["items"][1]["override_id"], id);
}

/// The default policy in `general`, and one for `search` in `ops`.
async fn two_workspaces(pool: PgPool) -> Api {
    let api = Api::new(pool).await;
    api.add_policy().await;
    api.workspace("org_1", "ops").await;
    let steps = json!([{ "after_minutes": 0, "person": "eva", "notify": ["push"] }]);
    let policy = json!({ "name": "Search", "workspace": "ops", "services": ["search"],
        "steps": steps });
    let answer = api.put("/v1/escalation-policies/search", policy).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    api
}

fn ids(list: &Value) -> Vec<&str> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect()
}

#[sqlx::test(migrations = false)]
async fn schedules_and_policies_are_in_a_workspace(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let refused = api.put("/v1/schedules/primary", weekly(&["noor"])).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.body);
    assert_eq!(refused.body["code"], "workspace_required");
    let mut body = weekly(&["noor"]);
    body["workspace"] = json!("nope");
    let refused = api.put("/v1/schedules/primary", body.clone()).await;
    assert_eq!(refused.body["code"], "unknown_workspace");
    body["workspace"] = json!("ops");
    let made = api.put("/v1/schedules/primary", body).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    assert_eq!(made.body["workspace"], "ops");
    // Left out, it stays where it is.
    let saved = api.put("/v1/schedules/primary", weekly(&["eva"])).await;
    assert_eq!(saved.body["workspace"], "ops");
    let read = api.get("/v1/schedules/primary").await;
    assert_eq!(read.body, saved.body);
    for (workspace, count) in [("ops", 1), ("general", 0)] {
        let list = api
            .get(&format!("/v1/schedules?workspace={workspace}"))
            .await;
        assert_eq!(ids(&list.body).len(), count, "{workspace}");
    }
    let list = api.get("/v1/escalation-policies?workspace=ops").await.body;
    assert_eq!(ids(&list), ["search"]);
    for path in [
        "/v1/schedules?workspace=nope",
        "/v1/escalation-policies?workspace=nope",
        "/v1/alerts?workspace=nope",
        "/v1/incidents?workspace=nope",
        "/v1/on-call?service=search&workspace=nope",
    ] {
        let refused = api.get(path).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{path}");
        assert_eq!(refused.body["code"], "unknown_workspace", "{path}");
    }

    // It never moves, and a refused change saves nothing.
    let mut body = weekly(&["eva"]);
    body["workspace"] = json!("general");
    let refused = api
        .send(
            &api.agent,
            "PUT",
            "/v1/schedules/primary",
            &[],
            body.clone(),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    body["people"] = json!(["noor"]);
    let refused = api.put("/v1/schedules/primary", body.clone()).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.body);
    assert_eq!(refused.body["code"], "workspace_fixed");
    let after = api.get("/v1/schedules/primary").await;
    assert_eq!(after.body, saved.body);

    // Nothing new in an archived workspace. What is there can still be changed, also when
    // it says where it is.
    api.archive_workspace("org_1", "ops").await;
    body["workspace"] = json!("ops");
    let refused = api.put("/v1/schedules/other", body.clone()).await;
    assert_eq!(refused.body["code"], "workspace_archived");
    let changed = api.put("/v1/schedules/primary", body).await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    let new = api.put("/v1/schedules/other", weekly(&["noor"])).await;
    assert_eq!(new.body["workspace"], "general", "{}", new.body);
    let list = api.get("/v1/escalation-policies?workspace=ops").await.body;
    assert_eq!(ids(&list), ["search"]);
}

async fn monitor(api: &Api, workspace: &str) -> String {
    service_token(&api.pool, "org_1", workspace, PRODUCT.permissions).await
}

/// Sends an event with these changes, and returns what came of it.
async fn send_event(api: &Api, token: &str, changes: Value) -> Value {
    let mut body = event();
    for (field, value) in changes.as_object().unwrap() {
        body[field] = value.clone();
    }
    let answer = api.post(token, "/v1/events", body).await;
    assert_eq!(answer.status, StatusCode::ACCEPTED, "{}", answer.body);
    answer.body
}

async fn workspace_of(api: &Api, received: &Value) -> Value {
    let id = received["alert_id"].as_str().unwrap();
    api.get(&format!("/v1/alerts/{id}")).await.body["workspace"].clone()
}

#[sqlx::test(migrations = false)]
async fn an_event_of_a_service_goes_to_the_workspace_of_its_token(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let ops = monitor(&api, "ops").await;
    // A service name is only looked up there: there is no default in ops, and that of
    // general does not stand in for it.
    let received = send_event(&api, &ops, json!({ "service": "other" })).await;
    assert_eq!(workspace_of(&api, &received).await, "ops");
    assert!(
        received["warning"]
            .as_str()
            .unwrap()
            .contains("Nobody is paged"),
        "{received}"
    );
    let named = send_event(&api, &ops, json!({ "service": "search" })).await;
    assert_eq!(named["warning"], Value::Null, "{named}");
    // And search is nothing special in general.
    let elsewhere = send_event(&api, &api.service, json!({ "service": "search" })).await;
    assert_eq!(workspace_of(&api, &elsewhere).await, "general");
    api.tick(0).await;
    let mut paged = api.paged().await;
    paged.sort();
    assert_eq!(paged, ["eva", "noor"]);

    // It can say its own workspace. Another one is like one that does not exist.
    send_event(&api, &ops, json!({ "workspace": "ops" })).await;
    for workspace in [json!("general"), json!("nowhere"), json!(12)] {
        let mut body = event();
        body["workspace"] = workspace;
        let refused = api.post(&ops, "/v1/events", body).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.body);
        assert_eq!(refused.body["code"], "unknown_workspace");
    }
    // An archived workspace never loses an alert.
    api.archive_workspace("org_1", "ops").await;
    let kept = send_event(&api, &ops, json!({ "dedup_key": "later" })).await;
    assert_eq!(kept["result"], "created", "{kept}");
    assert_eq!(workspace_of(&api, &kept).await, "ops");
}

/// Different letters of four bytes each, which Postgres cannot make smaller.
fn long_text(length: usize, mut seed: u32) -> String {
    (0..length)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            char::from_u32(0x20000 + (seed >> 16) % 0xA000).unwrap()
        })
        .collect()
}

#[sqlx::test(migrations = false)]
async fn an_event_with_the_longest_service_and_key_is_an_alert(pool: PgPool) {
    let api = Api::new(pool).await;
    let sent = json!({ "service": long_text(200, 1), "dedup_key": long_text(500, 2) });
    let first = send_event(&api, &api.service, sent.clone()).await;
    assert_eq!(first["result"], "created", "{first}");
    let again = send_event(&api, &api.service, sent.clone()).await;
    assert_eq!(again["result"], "merged", "{again}");
    assert_eq!(again["alert_id"], first["alert_id"]);
    let mut other = sent.clone();
    other["dedup_key"] = json!(long_text(500, 3));
    let other = send_event(&api, &api.service, other).await;
    assert_eq!(other["result"], "created", "{other}");
    let mut resolve = sent;
    resolve["action"] = json!("resolve");
    let resolved = send_event(&api, &api.service, resolve).await;
    assert_eq!(resolved["result"], "resolved", "{resolved}");
    assert_eq!(resolved["alert_id"], first["alert_id"]);
}

#[sqlx::test(migrations = false)]
async fn a_person_says_which_workspace_an_event_is_for(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let refused = api.post(&api.noor, "/v1/events", event()).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.body);
    assert_eq!(refused.body["code"], "workspace_required");
    let mut body = event();
    body["workspace"] = json!("ops");
    let received = send_event(&api, &api.noor, body).await;
    assert_eq!(workspace_of(&api, &received).await, "ops");
    api.archive_workspace("org_1", "ops").await;
    let received = send_event(&api, &api.noor, json!({ "dedup_key": "b" })).await;
    assert_eq!(workspace_of(&api, &received).await, "general");
}

#[sqlx::test(migrations = false)]
async fn two_workspaces_keep_their_own_alerts_for_one_key(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let ops = monitor(&api, "ops").await;
    let general = api.service.clone();
    let first = send_event(&api, &general, json!({})).await;
    let second = send_event(&api, &ops, json!({})).await;
    assert_eq!(second["result"], "created", "{second}");
    assert_ne!(first["alert_id"], second["alert_id"]);
    for (token, alert) in [(&general, &first), (&ops, &second)] {
        let again = send_event(&api, token, json!({})).await;
        assert_eq!(again["result"], "merged");
        assert_eq!(again["alert_id"], alert["alert_id"]);
    }
    let path = format!(
        "/v1/alerts/{}/acknowledge",
        second["alert_id"].as_str().unwrap()
    );
    let taken = api.post(&api.noor, &path, json!({})).await;
    assert_eq!(taken.body["status"], "acknowledged", "{}", taken.body);
    let resolve = json!({ "action": "resolve" });
    let resolved = send_event(&api, &ops, resolve.clone()).await;
    assert_eq!(resolved["alert_id"], second["alert_id"]);
    assert_eq!(send_event(&api, &ops, resolve).await["result"], "ignored");
    let still = send_event(&api, &general, json!({})).await;
    assert_eq!(still["result"], "merged", "{still}");

    // All at the same time: each workspace ends with exactly one open alert.
    let busy = json!({ "dedup_key": "busy" });
    let all = tokio::join!(
        send_event(&api, &general, busy.clone()),
        send_event(&api, &ops, busy.clone()),
        send_event(&api, &general, busy.clone()),
        send_event(&api, &ops, busy.clone()),
    );
    assert_eq!(all.0["alert_id"], all.2["alert_id"]);
    assert_eq!(all.1["alert_id"], all.3["alert_id"]);
    assert_ne!(all.0["alert_id"], all.1["alert_id"]);
    let resolve = json!({ "action": "resolve", "dedup_key": "busy" });
    let path = format!(
        "/v1/alerts/{}/acknowledge",
        all.0["alert_id"].as_str().unwrap()
    );
    let (taken, closed, other) = tokio::join!(
        api.post(&api.noor, &path, json!({})),
        send_event(&api, &general, resolve.clone()),
        send_event(&api, &ops, resolve.clone()),
    );
    assert!(
        taken.status == StatusCode::OK || taken.status == StatusCode::CONFLICT,
        "{}",
        taken.body
    );
    assert_eq!(closed["alert_id"], all.0["alert_id"]);
    assert_eq!(other["alert_id"], all.1["alert_id"]);
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM alerts WHERE dedup_key = 'busy' AND status <> 'resolved'",
    )
    .fetch_one(&api.pool)
    .await
    .unwrap();
    assert_eq!(open, 0);
}

#[sqlx::test(migrations = false)]
async fn who_is_on_call_only_looks_in_one_workspace(pool: PgPool) {
    let api = two_workspaces(pool).await;
    for (query, workspace, person) in [
        ("service=search&workspace=ops", "ops", "eva"),
        ("service=search&workspace=general", "general", "noor"),
    ] {
        let answer = api.get(&format!("/v1/on-call?{query}")).await.body;
        assert_eq!(answer["workspace"], workspace, "{query}: {answer}");
        assert_eq!(answer["steps"][0]["person"], person, "{query}: {answer}");
    }
    let answer = api.get("/v1/on-call?service=other&workspace=ops").await;
    assert_eq!(answer.body["code"], "no_policy", "{}", answer.body);
    let answer = api.get("/v1/on-call?service=search").await;
    assert_eq!(answer.body["code"], "workspace_required", "{}", answer.body);
}

#[sqlx::test(migrations = false)]
async fn an_incident_is_in_the_workspace_of_its_alert(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let ops = monitor(&api, "ops").await;
    let alert = send_event(&api, &ops, json!({})).await["alert_id"].clone();
    let declare = |body: Value| api.post(&api.noor, "/v1/incidents", body);
    let refused = declare(json!({ "title": "x", "severity": 2, "from_alert": alert,
        "workspace": "general" }))
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.body);
    assert_eq!(refused.body["code"], "other_workspace");
    let from = declare(json!({ "title": "One", "severity": 2, "from_alert": alert })).await;
    assert_eq!(from.status, StatusCode::CREATED, "{}", from.body);
    assert_eq!(from.body["workspace"], "ops");
    // Without an alert, it has to be said when it could be either.
    let none = declare(json!({ "title": "x", "severity": 2 })).await;
    assert_eq!(none.status, StatusCode::BAD_REQUEST, "{}", none.body);
    assert_eq!(none.body["code"], "workspace_required");
    api.workspace("org_1", "web").await;
    let given = declare(json!({ "title": "Two", "severity": 2, "workspace": "web" })).await;
    assert_eq!(given.body["workspace"], "web", "{}", given.body);
    for (workspace, title) in [("ops", "One"), ("web", "Two")] {
        let list = api
            .get(&format!("/v1/incidents?workspace={workspace}"))
            .await
            .body;
        assert_eq!(list["items"].as_array().unwrap().len(), 1, "{list}");
        assert_eq!(list["items"][0]["title"], title);
    }
    api.archive_workspace("org_1", "ops").await;
    api.archive_workspace("org_1", "web").await;
    let refused = declare(json!({ "title": "x", "severity": 2, "workspace": "ops" })).await;
    assert_eq!(refused.body["code"], "workspace_archived");
    // With one left to choose from, it goes there.
    let only = declare(json!({ "title": "Three", "severity": 2 })).await;
    assert_eq!(only.body["workspace"], "general", "{}", only.body);

    let (_, open) = api
        .tool(&api.agent, "list_open", json!({ "workspace": "ops" }))
        .await;
    assert_eq!(open["items"][0]["id"], alert, "{open}");
    assert_eq!(open["incidents"][0]["workspace"], "ops", "{open}");
    let (_, listed) = api.tool(&api.agent, "list_workspaces", json!({})).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 3);
    let question = json!({ "service": "x", "workspace": "nope" });
    let (failed, answer) = api.tool(&api.agent, "who_is_on_call", question).await;
    assert!(failed);
    assert_eq!(answer["code"], "unknown_workspace");
}

#[sqlx::test(migrations = false)]
async fn each_workspace_has_its_own_default_and_services(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let step = json!([{ "after_minutes": 0, "person": "eva", "notify": ["push"] }]);
    let policy = |name: &str| {
        json!({ "name": name, "workspace": "ops", "default": true, "services": ["search"],
            "steps": step })
    };
    let made = api
        .put("/v1/escalation-policies/search", policy("Search"))
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    let general = api.get("/v1/escalation-policies/default").await.body;
    assert_eq!(general["default"], true, "{general}");
    // The same service in two workspaces.
    let body = json!({ "name": "Ours", "workspace": "general", "services": ["search"],
        "steps": step });
    let made = api.put("/v1/escalation-policies/ours", body).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    // But only one of a workspace takes it.
    let body = json!({ "name": "Again", "workspace": "ops", "services": ["search"],
        "steps": step });
    let refused = api.put("/v1/escalation-policies/again", body).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.body);
    // Another default in ops takes over there, and only there.
    let body = json!({ "name": "Next", "workspace": "ops", "default": true, "steps": step });
    api.put("/v1/escalation-policies/next", body).await;
    for (id, default) in [("search", false), ("next", true), ("default", true)] {
        let found = api.get(&format!("/v1/escalation-policies/{id}")).await.body;
        assert_eq!(found["default"], default, "{found}");
    }
}

#[sqlx::test(migrations = false)]
async fn a_policy_and_its_schedules_stay_in_one_workspace(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let mut body = weekly(&["noor"]);
    body["workspace"] = json!("ops");
    body["starts_on"] = json!("2026-01-05");
    api.put("/v1/schedules/there", body).await;
    let policy = |workspace: &str, schedule: &str| {
        json!({ "name": "Web", "workspace": workspace, "services": ["web"],
            "steps": [{ "after_minutes": 0, "schedule": schedule, "notify": ["push"] }] })
    };
    // A schedule of another workspace is like one that does not exist.
    for who in [&api.noor, &api.service] {
        let path = "/v1/escalation-policies/web";
        api.same_as_unknown(who, "PUT", path, "there", "ghost", policy("general", "{}"))
            .await;
    }
    let made = api
        .put("/v1/escalation-policies/web", policy("ops", "there"))
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    // Neither of the two can leave, also a policy that only pages a person.
    let mut moved = weekly(&["noor"]);
    moved["workspace"] = json!("general");
    let person = json!({ "name": "Web", "workspace": "general", "services": ["web"],
        "steps": [{ "after_minutes": 0, "person": "eva", "notify": ["push"] }] });
    for (path, body) in [
        ("/v1/schedules/there", moved),
        ("/v1/escalation-policies/web", policy("general", "there")),
        ("/v1/escalation-policies/web", person),
    ] {
        let refused = api.put(path, body).await;
        assert_eq!(
            refused.status,
            StatusCode::CONFLICT,
            "{path}: {}",
            refused.body
        );
        assert_eq!(refused.body["code"], "workspace_fixed", "{path}");
    }
    // Nothing changed, and it still pages.
    assert_eq!(api.get("/v1/escalation-policies/web").await.body, made.body);
    let ops = monitor(&api, "ops").await;
    let received = send_event(&api, &ops, json!({ "service": "web" })).await;
    assert_eq!(workspace_of(&api, &received).await, "ops");
    api.tick(0).await;
    assert_eq!(api.paged().await.len(), 1);
}

#[sqlx::test(migrations = false)]
async fn another_organisations_workspace_is_unknown(pool: PgPool) {
    let api = Api::new(pool).await;
    let other = token(
        &api.pool,
        "org_2",
        ActorKind::Person,
        Some("noor"),
        PRODUCT.permissions,
    )
    .await;
    api.workspace("org_2", "theirs").await;
    let mut body = weekly(&["noor"]);
    body["workspace"] = json!("theirs");
    let refused = api.put("/v1/schedules/primary", body).await;
    assert_eq!(
        refused.body["code"], "unknown_workspace",
        "{}",
        refused.body
    );
    let refused = api.get("/v1/alerts?workspace=theirs").await;
    assert_eq!(refused.body["code"], "unknown_workspace");
    let theirs = api
        .send(
            &other,
            "GET",
            "/v1/alerts?workspace=theirs",
            &[],
            Value::Null,
        )
        .await;
    assert_eq!(theirs.status, StatusCode::OK, "{}", theirs.body);
    // Nor can the database hold it.
    api.put("/v1/schedules/primary", weekly(&["noor"])).await;
    let across = sqlx::query("UPDATE schedules SET workspace_id = 'wsk_org_2_theirs'")
        .execute(&api.pool)
        .await;
    assert!(across.is_err());
}

#[track_caller]
fn assert_full(answer: &polder_testing::Answer, title: &str) {
    assert_eq!(answer.body["code"], "limit_reached", "{}", answer.body);
    assert_eq!(answer.body["title"], title);
}

#[sqlx::test(migrations = false)]
async fn what_an_organisation_can_keep_has_limits(pool: PgPool) {
    let api = Api::new(pool).await;
    api.assert_limits(
        &PRODUCT,
        &[
            "events_a_day",
            "events_a_minute",
            "follow_ups",
            "incident_updates",
            "incidents",
            "overrides",
            "policies",
            "schedules",
        ],
    )
    .await;
    api.limit(&PRODUCT, "schedules", 1).await;
    let first = api.put("/v1/schedules/one", weekly(&["noor"])).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    let second = api.put("/v1/schedules/two", weekly(&["noor"])).await;
    assert_eq!(second.status, StatusCode::CONFLICT);
    assert_full(&second, "The limit of 1 schedules is reached");
    // What is there can still change.
    let again = api.put("/v1/schedules/one", weekly(&["eva"])).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);

    api.limit(&PRODUCT, "incident_updates", 1).await;
    let new = json!({ "title": "Down", "severity": 1, "services": ["api"] });
    let incident = api.post(&api.noor, "/v1/incidents", new).await;
    let path = format!(
        "/v1/incidents/{}/updates",
        incident.body["key"].as_str().unwrap()
    );
    let update = async |body: Value| api.post(&api.noor, &path, body).await;
    let first = update(json!({ "text": "Looking" })).await;
    assert!(first.status.is_success(), "{}", first.body);
    let second = update(json!({ "text": "Still looking" })).await;
    assert_full(&second, "The limit of 1 updates on one incident is reached");
    let end = update(json!({ "text": "Fixed", "status": "resolved" })).await;
    assert!(end.status.is_success(), "{}", end.body);
}

#[sqlx::test(migrations = false)]
async fn a_limit_on_events_never_stops_an_open_alert(pool: PgPool) {
    let api = Api::new(pool).await;
    for (resource, title) in [
        (
            "events_a_minute",
            "The limit of 1 events a minute from one token is reached",
        ),
        ("events_a_day", "The limit of 1 events a day is reached"),
    ] {
        sqlx::query("TRUNCATE events")
            .execute(&api.pool)
            .await
            .unwrap();
        api.limit(&PRODUCT, resource, 1).await;
        let key = json!({ "dedup_key": resource });
        let open = send_event(&api, &api.service, key.clone()).await;
        assert_eq!(open["result"], "created", "{open}");

        // A new alert is refused, and the sender can send it again with the same key.
        let other = [("idempotency-key", resource)];
        let mut body = event();
        body["dedup_key"] = json!(format!("{resource}-other"));
        let refused = api
            .send(&api.service, "POST", "/v1/events", &other, body.clone())
            .await;
        assert_eq!(
            refused.status,
            StatusCode::TOO_MANY_REQUESTS,
            "{}",
            refused.body
        );
        assert_full(&refused, title);
        assert!(refused.headers.contains_key("retry-after"));

        let repeat = send_event(&api, &api.service, key.clone()).await;
        assert_eq!(repeat["result"], "merged", "{repeat}");
        assert_eq!(repeat["event_id"], Value::Null);
        let end = json!({ "action": "resolve", "dedup_key": resource });
        let end = send_event(&api, &api.service, end).await;
        assert_eq!(end["result"], "resolved", "{end}");
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM events")
            .fetch_one(&api.pool)
            .await
            .unwrap();
        assert_eq!(kept, 1);

        api.limit(&PRODUCT, resource, 100).await;
        let later = api
            .send(&api.service, "POST", "/v1/events", &other, body)
            .await;
        assert_eq!(later.body["result"], "created", "{}", later.body);
    }
}

#[sqlx::test(migrations = false)]
async fn old_events_are_deleted_only_with_limits(pool: PgPool) {
    let api = Api::new(pool).await;
    api.trigger().await;
    sqlx::query("UPDATE events SET received_at = now() - interval '91 days'")
        .execute(&api.pool)
        .await
        .unwrap();
    api.trigger().await;
    let kept = async || -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM events")
            .fetch_one(&api.pool)
            .await
            .unwrap()
    };
    worker::clean(&api.pool, Utc::now()).await;
    assert_eq!(kept().await, 2);
    api.limit(&PRODUCT, "incidents", 1).await;
    worker::clean(&api.pool, Utc::now()).await;
    assert_eq!(kept().await, 1);
    let alerts = api.get("/v1/alerts").await;
    assert_eq!(alerts.body["items"][0]["event_count"], 2, "{}", alerts.body);
}
