//! Who sees and changes what in On-call, with a private and an open workspace.
//!
//! Noor is an admin and Mia is a member of `secret` and `open`, Eva of neither. Eva and
//! Mia are members of `general`.

#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use chrono::{TimeDelta, Utc};
use polder_core::auth::ActorKind;
use polder_on_call::{PRODUCT, worker::tick};
use polder_testing::{Answer, Api, token};
use serde_json::{Value, json};
use sqlx::PgPool;

struct World {
    api: Api,
    mia: String,
    /// An agent for Eva.
    agent: String,
    /// The alerts of `vault` and `shop`, in `secret` and `open`.
    hidden: String,
    open: String,
    /// The id of an override of the hidden schedule.
    cover: String,
}

async fn ok(api: &Api, token: &str, method: &str, path: &str, body: Value) -> Value {
    let answer = api.send(token, method, path, &[], body).await;
    assert!(answer.status.is_success(), "{path}: {}", answer.text);
    answer.body
}

fn rota(workspace: &str) -> Value {
    json!({ "name": "Rota", "workspace": workspace, "time_zone": "Europe/Amsterdam",
        "starts_on": "2027-01-04", "handoff_time": "09:00", "shift_days": 7,
        "people": ["mia"] })
}

fn step(after: i32, target: (&str, &str)) -> Value {
    json!({ "after_minutes": after, target.0: target.1, "notify": ["push"] })
}

async fn alert(api: &Api, service: &str) -> String {
    let body = json!({ "action": "trigger", "service": service, "dedup_key": "errors",
        "severity": 1, "title": format!("{service} is down") });
    let made = ok(api, &api.service, "POST", "/v1/events", body).await;
    made["alert_id"].as_str().unwrap().to_owned()
}

async fn world(pool: PgPool) -> World {
    let api = Api::new(&PRODUCT, pool).await;
    let mia = api.roles(&PRODUCT).await;
    let agent = token(
        &api.pool,
        "org_1",
        ActorKind::Agent,
        Some("eva"),
        PRODUCT.permissions,
    )
    .await;
    for (id, workspace) in [("vault-rota", "secret"), ("open-rota", "open")] {
        let path = format!("/v1/schedules/{id}");
        ok(&api, &api.noor, "PUT", &path, rota(workspace)).await;
    }
    for (id, body) in [
        (
            "default",
            json!({ "name": "Default", "workspace": "general", "default": true, "steps":
                [step(0, ("person", "noor")), step(5, ("schedule", "vault-rota"))] }),
        ),
        (
            "vault",
            json!({ "name": "Vault", "workspace": "secret", "services": ["vault"],
                "steps": [step(0, ("person", "mia"))] }),
        ),
        (
            "shop",
            json!({ "name": "Shop", "workspace": "open", "services": ["shop"],
                "steps": [step(0, ("person", "mia"))] }),
        ),
    ] {
        let path = format!("/v1/escalation-policies/{id}");
        ok(&api, &api.noor, "PUT", &path, body).await;
    }
    let hidden = alert(&api, "vault").await;
    let open = alert(&api, "shop").await;
    let body = json!({ "title": "vault is down", "severity": 2, "from_alert": hidden,
        "services": ["vault"] });
    ok(&api, &api.noor, "POST", "/v1/incidents", body).await;
    let path = "/v1/incidents/INC-1/follow-ups";
    let body = json!({ "text": "Rotate the keys" });
    ok(&api, &api.noor, "POST", path, body).await;
    let body = json!({ "person": "noor", "from": "2027-01-05T12:00:00Z",
        "until": "2027-01-05T20:00:00Z" });
    let path = "/v1/schedules/vault-rota/overrides";
    let cover = ok(&api, &api.noor, "POST", path, body).await;
    let cover = cover["id"].as_str().unwrap().to_owned();
    World {
        api,
        mia,
        agent,
        hidden,
        open,
        cover,
    }
}

fn assert_code(answer: &Answer, status: StatusCode, code: &str) {
    assert_eq!(answer.status, status, "{}", answer.text);
    assert_eq!(answer.body["code"], code, "{}", answer.text);
}

/// A tool answers the same for something hidden as for something unknown.
async fn same_tool(api: &Api, who: &str, tool: &str, arguments: Value, names: (&str, &str)) {
    let ask = async |name: &str| {
        let arguments = arguments.to_string().replace("{}", name);
        let arguments = serde_json::from_str(&arguments).unwrap();
        let (failed, answer) = api.tool(who, tool, arguments).await;
        assert!(failed, "{tool}: {answer}");
        answer.to_string()
    };
    let (hidden, unknown) = names;
    assert_eq!(
        ask(hidden).await.replace(hidden, unknown),
        ask(unknown).await,
        "{tool}"
    );
}

fn assert_nothing_hidden(found: &Value, hidden: &str) {
    let text = found.to_string();
    for word in [hidden, "vault", "INC-1", "secret", "keys"] {
        assert!(!text.contains(word), "{word}: {text}");
    }
}

#[sqlx::test(migrations = false)]
async fn an_outsider_finds_nothing_of_a_private_workspace(pool: PgPool) {
    let World {
        api,
        agent,
        hidden,
        cover,
        ..
    } = world(pool).await;
    for who in [&api.eva, &agent] {
        for path in [
            "/v1/alerts",
            "/v1/schedules",
            "/v1/escalation-policies",
            "/v1/escalation-policies/default",
            "/v1/incidents",
            "/v1/workspaces",
        ] {
            let found = ok(&api, who, "GET", path, Value::Null).await;
            assert_nothing_hidden(&found, &hidden);
        }
        // Who is on call for it is not told, and not guessed from the default policy.
        let path = "/v1/on-call?service=vault";
        let answer = api.send(who, "GET", path, &[], Value::Null).await;
        assert!(!answer.text.contains("mia"), "{}", answer.text);
        assert!(!answer.text.contains("noor"), "{}", answer.text);

        for path in [
            "/v1/alerts?workspace={}",
            "/v1/schedules?workspace={}",
            "/v1/escalation-policies?workspace={}",
            "/v1/incidents?workspace={}",
            "/v1/on-call?service=web&workspace={}",
        ] {
            api.same_as_unknown(who, "GET", path, "secret", "nowhere", Value::Null)
                .await;
        }
        for path in ["/v1/alerts/{}", "/v1/alerts/{}/timeline"] {
            api.same_as_unknown(who, "GET", path, &hidden, "alr_nothere", Value::Null)
                .await;
        }
        for path in [
            "/v1/schedules/{}",
            "/v1/schedules/{}/shifts",
            "/v1/escalation-policies/{}",
        ] {
            let (name, unknown) = match path.contains("policies") {
                true => ("vault", "ghost"),
                false => ("vault-rota", "ghost-rota"),
            };
            api.same_as_unknown(who, "GET", path, name, unknown, Value::Null)
                .await;
        }
        for path in [
            "/v1/incidents/{}",
            "/v1/incidents/{}/timeline",
            "/v1/incidents/{}/postmortem",
        ] {
            api.same_as_unknown(who, "GET", path, "INC-1", "INC-9", Value::Null)
                .await;
        }
        for action in ["acknowledge", "escalate", "resolve"] {
            let path = format!("/v1/alerts/{{}}/{action}");
            api.same_as_unknown(who, "POST", &path, &hidden, "alr_nothere", json!({}))
                .await;
        }
        for (method, path, body) in [
            ("POST", "/v1/incidents/{}/updates", json!({ "text": "x" })),
            ("POST", "/v1/incidents/{}/resolve", json!({ "text": "x" })),
            (
                "PUT",
                "/v1/incidents/{}/roles/lead",
                json!({ "person": "eva" }),
            ),
            (
                "POST",
                "/v1/incidents/{}/follow-ups",
                json!({ "text": "x" }),
            ),
            ("POST", "/v1/incidents/{}/follow-ups/1/done", json!({})),
            ("POST", "/v1/incidents/{}/follow-ups/1/reopen", json!({})),
        ] {
            api.same_as_unknown(who, method, path, "INC-1", "INC-9", body)
                .await;
        }
        let body = json!({ "title": "x", "severity": 2, "from_alert": "{}" });
        api.same_as_unknown(who, "POST", "/v1/incidents", &hidden, "alr_nothere", body)
            .await;
        let body = json!({ "title": "x", "severity": 2, "workspace": "{}" });
        api.same_as_unknown(who, "POST", "/v1/incidents", "secret", "nowhere", body)
            .await;

        let (failed, open) = api.tool(who, "list_open", json!({})).await;
        assert!(!failed, "{open}");
        assert_nothing_hidden(&open, &hidden);
        let question = json!({ "service": "vault" });
        let (_, answer) = api.tool(who, "who_is_on_call", question).await;
        assert!(!answer.to_string().contains("mia"), "{answer}");
        let names = (hidden.as_str(), "alr_nothere");
        same_tool(&api, who, "get_details", json!({ "alert_id": "{}" }), names).await;
        same_tool(
            &api,
            who,
            "acknowledge_alert",
            json!({ "alert_id": "{}" }),
            names,
        )
        .await;
        let new = json!({ "title": "x", "severity": 2, "from_alert": "{}" });
        same_tool(&api, who, "declare_incident", new, names).await;
        let names = ("INC-1", "INC-9");
        let asked = json!({ "incident_key": "{}" });
        same_tool(&api, who, "get_details", asked, names).await;
        let asked = json!({ "incident_key": "{}", "text": "x" });
        same_tool(&api, who, "post_update", asked.clone(), names).await;
        same_tool(&api, who, "add_follow_up", asked, names).await;
    }
    // What an agent may never do.
    let body = json!({ "person": "eva", "from": "2027-01-05T12:00:00Z",
        "until": "2027-01-05T20:00:00Z" });
    let path = "/v1/schedules/{}/overrides";
    api.same_as_unknown(&api.eva, "POST", path, "vault-rota", "ghost-rota", body)
        .await;
    let path = format!("/v1/schedules/{{}}/overrides/{cover}");
    let answer = api
        .send(
            &api.eva,
            "DELETE",
            &path.replace("{}", "vault-rota"),
            &[],
            Value::Null,
        )
        .await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.text);
    // A hidden schedule cannot be put in a policy.
    let body = json!({ "name": "Web", "workspace": "general", "services": ["web"],
        "steps": [step(0, ("schedule", "{}"))] });
    let path = "/v1/escalation-policies/web";
    api.same_as_unknown(&api.eva, "PUT", path, "vault-rota", "ghost-rota", body)
        .await;
    // A key that is taken only says that it is taken.
    for (path, body) in [
        ("/v1/schedules/vault-rota", rota("general")),
        (
            "/v1/escalation-policies/vault",
            json!({ "name": "x", "workspace": "general", "steps": [step(0, ("person", "eva"))] }),
        ),
    ] {
        let answer = api.send(&api.eva, "PUT", path, &[], body).await;
        assert_code(&answer, StatusCode::CONFLICT, "id_taken");
        assert!(!answer.text.contains("secret"), "{}", answer.text);
    }
}

#[sqlx::test(migrations = false)]
async fn saving_a_policy_keeps_the_steps_that_are_hidden(pool: PgPool) {
    let World { api, .. } = world(pool).await;
    let path = "/v1/escalation-policies/default";
    let seen = ok(&api, &api.eva, "GET", path, Value::Null).await;
    assert_eq!(seen["steps"].as_array().unwrap().len(), 1, "{seen}");
    let body = json!({ "name": "Renamed", "default": true,
        "steps": [step(0, ("person", "eva"))] });
    ok(&api, &api.eva, "PUT", path, body).await;
    let kept = ok(&api, &api.noor, "GET", path, Value::Null).await;
    assert_eq!(kept["steps"].as_array().unwrap().len(), 2, "{kept}");
    assert_eq!(kept["steps"][0]["person"], "eva");
    assert_eq!(kept["steps"][1]["schedule"], "vault-rota");
}

#[sqlx::test(migrations = false)]
async fn an_open_workspace_is_read_by_all_and_changed_by_its_members(pool: PgPool) {
    let World {
        api,
        mia,
        agent,
        open,
        ..
    } = world(pool).await;
    for who in [&api.eva, &agent] {
        let path = format!("/v1/alerts/{open}");
        ok(&api, who, "GET", &path, Value::Null).await;
        ok(&api, who, "GET", "/v1/schedules/open-rota", Value::Null).await;
        let path = format!("{path}/acknowledge");
        let answer = api.send(who, "POST", &path, &[], json!({})).await;
        assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
    }
    for (path, body) in [
        ("/v1/schedules/open-rota", rota("open")),
        // Moving needs the right to change both.
        (
            "/v1/escalation-policies/default",
            json!({ "name": "x", "workspace": "open", "default": true,
                "steps": [step(0, ("person", "eva"))] }),
        ),
    ] {
        let answer = api.send(&api.eva, "PUT", path, &[], body).await;
        assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
    }
    let path = format!("/v1/alerts/{open}/acknowledge");
    ok(&api, &mia, "POST", &path, json!({})).await;
}

#[sqlx::test(migrations = false)]
async fn paging_and_members_do_not_depend_on_who_asks(pool: PgPool) {
    let World {
        api, mia, hidden, ..
    } = world(pool).await;
    tick(&api.pool, Utc::now() + TimeDelta::minutes(1))
        .await
        .unwrap();
    let paged: Vec<String> = sqlx::query_scalar("SELECT person_key FROM pages WHERE alert_id = $1")
        .bind(&hidden)
        .fetch_all(&api.pool)
        .await
        .unwrap();
    assert_eq!(paged, ["mia"]);
    for who in [&mia, &api.noor, &api.service] {
        let path = format!("/v1/alerts/{hidden}");
        ok(&api, who, "GET", &path, Value::Null).await;
        ok(&api, who, "GET", "/v1/incidents/INC-1", Value::Null).await;
        let found = ok(&api, who, "GET", "/v1/alerts", Value::Null).await;
        assert_eq!(found["items"].as_array().unwrap().len(), 2);
    }
    let path = format!("/v1/alerts/{hidden}/acknowledge");
    ok(&api, &mia, "POST", &path, json!({})).await;
}

#[sqlx::test(migrations = false)]
async fn whoever_is_paged_can_handle_that_alert_and_sees_nothing_else(pool: PgPool) {
    let World {
        api, agent, hidden, ..
    } = world(pool).await;
    let body = json!({ "name": "Vault", "services": ["vault"],
        "steps": [step(0, ("person", "mia")), step(5, ("person", "eva"))] });
    let path = "/v1/escalation-policies/vault";
    ok(&api, &api.noor, "PUT", path, body).await;
    let body = json!({ "action": "trigger", "service": "vault", "dedup_key": "again",
        "severity": 1, "title": "Locked out" });
    let made = ok(&api, &api.service, "POST", "/v1/events", body).await;
    let mine = made["alert_id"].as_str().unwrap();
    let path = format!("/v1/alerts/{mine}");

    // Not before it is their turn.
    tick(&api.pool, Utc::now() + TimeDelta::minutes(1))
        .await
        .unwrap();
    let answer = api.send(&api.eva, "GET", &path, &[], Value::Null).await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.text);

    tick(&api.pool, Utc::now() + TimeDelta::minutes(6))
        .await
        .unwrap();
    for who in [&api.eva, &agent] {
        let found = ok(&api, who, "GET", &path, Value::Null).await;
        assert_eq!(found["workspace"], Value::Null, "{found}");
        let found = ok(&api, who, "GET", "/v1/alerts", Value::Null).await;
        assert!(found.to_string().contains(mine), "{found}");
        assert!(!found.to_string().contains(&hidden), "{found}");
        assert!(!found.to_string().contains("secret"), "{found}");
        for path in [
            path.replace(mine, &hidden),
            "/v1/incidents/INC-1".to_owned(),
        ] {
            let answer = api.send(who, "GET", &path, &[], Value::Null).await;
            assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.text);
        }
    }
    let path = format!("{path}/acknowledge");
    let taken = ok(&api, &api.eva, "POST", &path, json!({})).await;
    assert_eq!(taken["acknowledged_by"], "eva");
    assert_eq!(taken["workspace"], Value::Null, "{taken}");
}
