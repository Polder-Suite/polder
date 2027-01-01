//! Who sees and changes what in On-call, with a private and an open workspace.
//!
//! Noor is an admin and Mia is a member of `secret` and `open`, Eva of neither. Eva and
//! Mia are members of `general`.

#![allow(clippy::unwrap_used)]

use axum::http::StatusCode;
use chrono::{TimeDelta, Utc};
use polder_core::auth::ActorKind;
use polder_on_call::{PRODUCT, worker::tick};
use polder_testing::{Answer, Api, service_token, token};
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
    /// A monitoring tool of `secret`.
    monitor: String,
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

async fn alert(api: &Api, token: &str, service: &str) -> String {
    let body = json!({ "action": "trigger", "service": service, "dedup_key": "errors",
        "severity": 1, "title": format!("{service} is down") });
    let made = ok(api, token, "POST", "/v1/events", body).await;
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
                [step(0, ("person", "noor"))] }),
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
    let monitor = service_token(&api.pool, "org_1", "secret", PRODUCT.permissions).await;
    let shop = service_token(&api.pool, "org_1", "open", PRODUCT.permissions).await;
    let hidden = alert(&api, &monitor, "vault").await;
    let open = alert(&api, &shop, "shop").await;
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
        monitor,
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
        // Who is on call for it is not told. The answer is about their own workspace.
        let path = "/v1/on-call?service=vault";
        let answer = api.send(who, "GET", path, &[], Value::Null).await;
        assert!(!answer.text.contains("mia"), "{}", answer.text);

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
    let path = "/v1/schedules/open-rota";
    let answer = api.send(&api.eva, "PUT", path, &[], rota("open")).await;
    assert_code(&answer, StatusCode::FORBIDDEN, "not_a_member");
    // Nothing moves, and a workspace that is hidden is not given away by that.
    let path = "/v1/escalation-policies/default";
    let policy = |workspace: &str| {
        json!({ "name": "x", "workspace": workspace, "default": true,
            "steps": [step(0, ("person", "eva"))] })
    };
    for who in [&api.eva, &mia, &api.noor] {
        let answer = api.send(who, "PUT", path, &[], policy("open")).await;
        assert_code(&answer, StatusCode::CONFLICT, "workspace_fixed");
    }
    api.same_as_unknown(&api.eva, "PUT", path, "secret", "ghost", policy("{}"))
        .await;
    let path = format!("/v1/alerts/{open}/acknowledge");
    ok(&api, &mia, "POST", &path, json!({})).await;
}

#[sqlx::test(migrations = false)]
async fn paging_and_members_do_not_depend_on_who_asks(pool: PgPool) {
    let World {
        api,
        mia,
        hidden,
        monitor,
        ..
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
    for (who, count) in [(&mia, 2), (&api.noor, 2), (&monitor, 1)] {
        let path = format!("/v1/alerts/{hidden}");
        ok(&api, who, "GET", &path, Value::Null).await;
        ok(&api, who, "GET", "/v1/incidents/INC-1", Value::Null).await;
        let found = ok(&api, who, "GET", "/v1/alerts", Value::Null).await;
        assert_eq!(found["items"].as_array().unwrap().len(), count);
    }
    let path = format!("/v1/alerts/{hidden}/acknowledge");
    ok(&api, &mia, "POST", &path, json!({})).await;
}

#[sqlx::test(migrations = false)]
async fn whoever_is_paged_can_handle_that_alert_and_sees_nothing_else(pool: PgPool) {
    let World {
        api,
        agent,
        hidden,
        monitor,
        ..
    } = world(pool).await;
    // Eva is put in the policy while a member, and leaves the workspace afterwards.
    sqlx::query(
        "INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
         SELECT organisation_id, id, 'sub_eva', 'member' FROM workspaces WHERE key = 'secret'",
    )
    .execute(&api.pool)
    .await
    .unwrap();
    let body = json!({ "name": "Vault", "services": ["vault"],
        "steps": [step(0, ("person", "mia")), step(5, ("person", "eva"))] });
    let path = "/v1/escalation-policies/vault";
    ok(&api, &api.noor, "PUT", path, body).await;
    sqlx::query(
        "DELETE FROM workspace_members WHERE subject = 'sub_eva' AND role = 'member'
        AND workspace_id IN (SELECT id FROM workspaces WHERE key = 'secret')",
    )
    .execute(&api.pool)
    .await
    .unwrap();
    // It still pages them, and says that they are not a member anymore.
    let found = ok(&api, &api.noor, "GET", path, Value::Null).await;
    assert_eq!(found["not_members"], json!(["eva"]), "{found}");
    let body = json!({ "action": "trigger", "service": "vault", "dedup_key": "again",
        "severity": 1, "title": "Locked out" });
    let made = ok(&api, &monitor, "POST", "/v1/events", body).await;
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
        // The screens always ask for one workspace. What you are paged for is in there.
        let path_in = "/v1/alerts?workspace=general";
        let found = ok(&api, who, "GET", path_in, Value::Null).await;
        assert!(found.to_string().contains(mine), "{found}");
        assert!(!found.to_string().contains(&hidden), "{found}");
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

#[sqlx::test(migrations = false)]
async fn only_members_are_put_in_a_rota_or_a_policy(pool: PgPool) {
    let World { api, .. } = world(pool).await;
    let names = async |path: &str| {
        let found = ok(&api, &api.noor, "GET", path, Value::Null).await;
        let items = found["items"].as_array().unwrap().clone();
        items
            .iter()
            .map(|person| person["key"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names("/v1/people?workspace=secret").await, ["mia", "noor"]);
    assert_eq!(
        names("/v1/people?workspace=general").await,
        ["eva", "mia", "noor"]
    );

    let mut rotation = rota("secret");
    rotation["people"] = json!(["mia", "eva"]);
    let step_of_eva = json!({ "name": "x", "workspace": "secret",
        "steps": [step(0, ("person", "eva"))] });
    let cover = json!({ "person": "eva", "from": "2027-01-06T12:00:00Z",
        "until": "2027-01-06T20:00:00Z" });
    for (method, path, body) in [
        ("PUT", "/v1/schedules/vault-rota", rotation),
        ("PUT", "/v1/escalation-policies/other", step_of_eva),
        ("POST", "/v1/schedules/vault-rota/overrides", cover),
    ] {
        let answer = api.send(&api.noor, method, path, &[], body).await;
        assert_code(&answer, StatusCode::BAD_REQUEST, "not_in_workspace");
        assert!(answer.text.contains("eva"), "{}", answer.text);
    }
    // An admin of the organisation can be, without being a member.
    let mut rotation = rota("general");
    rotation["people"] = json!(["noor"]);
    ok(&api, &api.noor, "PUT", "/v1/schedules/new-rota", rotation).await;

    // Who leaves stays in it, is shown, and the rest can still be saved.
    sqlx::query("DELETE FROM workspace_members WHERE subject = 'sub_mia'")
        .execute(&api.pool)
        .await
        .unwrap();
    let path = "/v1/schedules/vault-rota";
    let found = ok(&api, &api.noor, "GET", path, Value::Null).await;
    assert_eq!(found["not_members"], json!(["mia"]), "{found}");
    let mut rotation = rota("secret");
    rotation["name"] = json!("Renamed");
    ok(&api, &api.noor, "PUT", path, rotation).await;
}

#[sqlx::test(migrations = false)]
async fn a_token_of_a_service_reaches_only_its_workspace(pool: PgPool) {
    let World {
        api, open, monitor, ..
    } = world(pool).await;
    for (path, expected) in [
        ("/v1/alerts", 1),
        ("/v1/schedules", 1),
        ("/v1/escalation-policies", 1),
        ("/v1/incidents", 1),
        ("/v1/workspaces", 1),
    ] {
        let found = ok(&api, &monitor, "GET", path, Value::Null).await;
        assert_eq!(found["items"].as_array().unwrap().len(), expected, "{path}");
    }
    let path = "/v1/alerts/{}";
    api.same_as_unknown(&monitor, "GET", path, &open, "alr_nothere", Value::Null)
        .await;
    for action in ["acknowledge", "resolve"] {
        let path = format!("/v1/alerts/{{}}/{action}");
        api.same_as_unknown(&monitor, "POST", &path, &open, "alr_nothere", json!({}))
            .await;
    }
    let path = "/v1/on-call?service=shop&workspace={}";
    api.same_as_unknown(&monitor, "GET", path, "open", "nowhere", Value::Null)
        .await;
    // Without a workspace it is asked in its own, where no policy handles the shop.
    let path = "/v1/on-call?service=shop";
    let answer = api.send(&monitor, "GET", path, &[], Value::Null).await;
    assert_code(&answer, StatusCode::CONFLICT, "no_policy");
    let answer = ok(
        &api,
        &monitor,
        "GET",
        "/v1/on-call?service=vault",
        Value::Null,
    )
    .await;
    assert_eq!(answer["workspace"], "secret", "{answer}");
}
