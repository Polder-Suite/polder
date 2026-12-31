#![allow(clippy::unwrap_used)]

use std::ops::Deref;

use axum::http::StatusCode;
use chrono::{TimeDelta, Utc};
use polder_core::auth::ActorKind;
use polder_on_call::{PRODUCT, worker::tick};
use polder_testing::token;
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

    // Moving, by a person. An agent may not change these at all.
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
    let moved = api.put("/v1/schedules/primary", body.clone()).await;
    assert_eq!(moved.body["workspace"], "general");

    // Nothing new in an archived workspace, and nothing moves there.
    api.archive_workspace("org_1", "ops").await;
    body["workspace"] = json!("ops");
    for path in ["/v1/schedules/primary", "/v1/schedules/other"] {
        let refused = api.put(path, body.clone()).await;
        assert_eq!(refused.body["code"], "workspace_archived", "{path}");
    }
    let new = api.put("/v1/schedules/other", weekly(&["noor"])).await;
    assert_eq!(new.body["workspace"], "general", "{}", new.body);
    let list = api.get("/v1/escalation-policies?workspace=ops").await.body;
    assert_eq!(ids(&list), ["search"]);
}

#[sqlx::test(migrations = false)]
async fn an_alert_is_in_the_workspace_of_its_policy(pool: PgPool) {
    let api = two_workspaces(pool).await;
    let in_general = api.trigger().await;
    let mut search = event();
    search["service"] = json!("search");
    // An archived workspace never loses an alert.
    api.archive_workspace("org_1", "ops").await;
    let answer = api.post(&api.service, "/v1/events", search).await;
    assert_eq!(answer.status, StatusCode::ACCEPTED, "{}", answer.body);
    let in_ops = answer.body["alert_id"].as_str().unwrap().to_owned();
    let read = api.get(&format!("/v1/alerts/{in_ops}")).await.body;
    assert_eq!(read["workspace"], "ops");
    let list = api.get("/v1/alerts?workspace=ops").await.body;
    assert_eq!(ids(&list), [&in_ops]);
    let list = api.get("/v1/alerts?workspace=general").await.body;
    assert_eq!(ids(&list), [&in_general]);
    let taken = api
        .post(
            &api.noor,
            &format!("/v1/alerts/{in_ops}/acknowledge"),
            json!({}),
        )
        .await;
    assert_eq!(taken.body["workspace"], "ops", "{}", taken.body);

    // Asking in another workspace never reads as if nobody is paged.
    let answer = api
        .get("/v1/on-call?service=search&workspace=general")
        .await;
    assert_eq!(answer.status, StatusCode::CONFLICT, "{}", answer.body);
    assert_eq!(answer.body["code"], "other_workspace");
    assert!(answer.body["title"].as_str().unwrap().contains("ops"));
    let answer = api.get("/v1/on-call?service=search").await.body;
    assert_eq!(answer["workspace"], "ops");
    assert_eq!(answer["steps"][0]["person"], "eva");

    // Without a policy there is no workspace, and it is never filtered away.
    sqlx::raw_sql("DELETE FROM service_policies; DELETE FROM escalation_policies")
        .execute(&api.pool)
        .await
        .unwrap();
    let mut other = event();
    other["service"] = json!("other");
    let answer = api.post(&api.service, "/v1/events", other).await;
    let nowhere = answer.body["alert_id"].as_str().unwrap().to_owned();
    let list = api.get("/v1/alerts?workspace=ops").await.body;
    assert_eq!(ids(&list), [&nowhere, &in_ops]);

    // An incident takes the workspace of its alert, or the one given.
    let declare = |body: Value| api.post(&api.noor, "/v1/incidents", body);
    let from = declare(json!({ "title": "One", "severity": 2, "from_alert": in_general })).await;
    assert_eq!(from.status, StatusCode::CREATED, "{}", from.body);
    assert_eq!(from.body["workspace"], "general");
    let none = declare(json!({ "title": "Two", "severity": 2 })).await;
    assert_eq!(none.body["workspace"], Value::Null, "{}", none.body);
    let refused = declare(json!({ "title": "x", "severity": 2, "workspace": "ops" })).await;
    assert_eq!(refused.body["code"], "workspace_archived");
    api.workspace("org_1", "web").await;
    let given = declare(json!({ "title": "Three", "severity": 2, "workspace": "web" })).await;
    assert_eq!(given.body["workspace"], "web", "{}", given.body);
    let list = api.get("/v1/incidents?workspace=web").await.body;
    let titles: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Three", "Two"]);

    let (_, open) = api
        .tool(&api.agent, "list_open", json!({ "workspace": "web" }))
        .await;
    assert_eq!(open["items"][0]["id"], json!(nowhere));
    assert_eq!(open["incidents"][0]["workspace"], "web", "{open}");
    let (_, listed) = api.tool(&api.agent, "list_workspaces", json!({})).await;
    assert_eq!(listed["items"].as_array().unwrap().len(), 3);
    let question = json!({ "service": "x", "workspace": "nope" });
    let (failed, answer) = api.tool(&api.agent, "who_is_on_call", question).await;
    assert!(failed);
    assert_eq!(answer["code"], "unknown_workspace");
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
