#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/people.rs"]
mod people;
#[path = "common/site.rs"]
mod site;

use std::time::Duration;

use axum::http::StatusCode;
use common::PRODUCT;
use people::assert_code;
use polder_core::auth::ActorKind;
use polder_testing::{Answer, send};
use serde_json::{Value, json};
use site::{PASSWORD, SAME_SITE, Site};
use sqlx::PgPool;

impl Site {
    async fn make(&self, cookie: &str, body: Value) -> Answer {
        self.send("PUT", "/v1/tokens", cookie, body).await
    }

    /// Returns the id and the secret.
    async fn made(&self, cookie: &str, name: &str, kind: &str, names: &[&str]) -> (String, String) {
        let body = json!({ "name": name, "kind": kind, "permissions": names });
        let answer = self.make(cookie, body).await;
        assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        (
            text(&answer.body["token"]["id"]),
            text(&answer.body["secret"]),
        )
    }

    async fn list(&self, cookie: &str) -> Vec<Value> {
        let answer = self.send("GET", "/v1/tokens", cookie, Value::Null).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        answer.body["items"].as_array().unwrap().clone()
    }

    async fn revoke(&self, cookie: &str, id: &str) -> Answer {
        let path = format!("/v1/tokens/{id}");
        self.send("DELETE", &path, cookie, Value::Null).await
    }

    async fn revoke_with(&self, token: &str, id: &str) -> Answer {
        let path = format!("/v1/tokens/{id}");
        self.with_token(token, "DELETE", &path, Value::Null).await
    }

    /// What the API and MCP say to this token.
    async fn works(&self, token: &str) -> [StatusCode; 2] {
        let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });
        [
            self.with_token(token, "GET", "/v1/session", Value::Null)
                .await
                .status,
            self.with_token(token, "POST", "/mcp", ping).await.status,
        ]
    }

    async fn permissions_of(&self, token: &str) -> Value {
        let answer = self
            .with_token(token, "GET", "/v1/session", Value::Null)
            .await;
        answer.body["permissions"].clone()
    }

    async fn id_of(&self, token: &str) -> String {
        let answer = self
            .with_token(token, "GET", "/v1/tokens", Value::Null)
            .await;
        // A token without accounts:write sees only itself.
        assert_eq!(answer.body["items"].as_array().unwrap().len(), 1);
        answer.body["items"][0]["id"].as_str().unwrap().to_owned()
    }
}

const WORKS: [StatusCode; 2] = [StatusCode::OK; 2];
const STOPPED: [StatusCode; 2] = [StatusCode::UNAUTHORIZED; 2];

fn names(tokens: &[Value]) -> Vec<&str> {
    let mut names: Vec<&str> = tokens
        .iter()
        .map(|token| token["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    names
}

#[sqlx::test(migrations = false)]
async fn a_token_is_made_listed_used_and_revoked(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join(&noor, "eva", &["people:read"]).await;
    let body = json!({
        "name": " Nightly report ",
        "kind": "agent",
        "permissions": ["people:read", "people:read"],
    });
    let made = site.make(&eva, body).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.headers["cache-control"], "no-store");
    let secret = made.body["secret"].as_str().unwrap();
    let token = &made.body["token"];
    let id = token["id"].as_str().unwrap();
    for (field, value) in [
        ("name", json!("Nightly report")),
        ("kind", json!("agent")),
        ("person", json!("eva")),
        ("person_name", json!("eva")),
        ("permissions", json!(["people:read"])),
        ("made_by", json!("eva")),
        ("last_used_at", Value::Null),
    ] {
        assert_eq!(token[field], value, "{field}");
    }

    // The session of this browser is not a token.
    let answer = site.send("GET", "/v1/tokens", &eva, Value::Null).await;
    assert_eq!(answer.body["items"], json!([token]));
    assert!(!answer.text.contains(secret));
    assert!(!answer.text.contains("hash"));

    assert_eq!(site.works(secret).await, WORKS);
    assert_eq!(site.revoke(&eva, id).await.status, StatusCode::NO_CONTENT);
    assert_eq!(site.works(secret).await, STOPPED);
    assert!(site.list(&eva).await.is_empty());
    assert_code(
        &site.revoke(&eva, id).await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
}

#[sqlx::test(migrations = false)]
async fn a_token_expires_unless_someone_chooses_never(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let body = |name: &str, days: Value| {
        json!({
            "name": name, "kind": "person", "permissions": ["people:read"], "expires_in_days": days
        })
    };
    for days in [
        json!(0),
        json!(-1),
        json!(366),
        json!("forever"),
        json!(1.5),
    ] {
        let answer = site.make(&noor, body("wrong", days)).await;
        assert!(answer.status.is_client_error(), "{}", answer.body);
    }
    assert!(site.list(&noor).await.is_empty());

    site.made(&noor, "default", "person", &["people:read"])
        .await;
    // An empty value may be a mistake, so it is not the same as never.
    for (name, days) in [
        ("null", Value::Null),
        ("week", json!(7)),
        ("never", json!("never")),
    ] {
        let answer = site.make(&noor, body(name, days)).await;
        assert_eq!(answer.status, StatusCode::CREATED, "{}", answer.body);
    }
    let days: Vec<(String, Option<i32>)> = sqlx::query_as(
        "SELECT name, extract(day FROM expires_at - created_at)::int
         FROM api_tokens ORDER BY created_at",
    )
    .fetch_all(&site.pool)
    .await
    .unwrap();
    let expected = [
        ("default", Some(90)),
        ("null", Some(90)),
        ("week", Some(7)),
        ("never", None),
    ]
    .map(|(name, days)| (name.to_owned(), days));
    assert_eq!(days, expected);

    let (id, secret) = site.made(&noor, "short", "person", &["people:read"]).await;
    site.sql("UPDATE tokens SET expires_at = now() WHERE name = 'short'")
        .await;
    assert_eq!(site.works(&secret).await, STOPPED);
    // It stays in the list, so that someone can see why it stopped.
    assert!(names(&site.list(&noor).await).contains(&"short"));
    // The name is free again.
    site.made(&noor, "short", "person", &["people:read"]).await;
    assert_eq!(site.revoke(&noor, &id).await.status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = false)]
async fn a_new_token_says_what_is_wrong_with_it(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let good = json!({ "name": "script", "kind": "person", "permissions": ["people:read"] });
    let with = |field: &str, value: Value| {
        let mut body = good.clone();
        body[field] = value;
        body
    };
    for body in [
        with("name", json!("  ")),
        with("name", json!("x".repeat(101))),
        with("permissions", json!([])),
        with("permissions", json!(["people:fly"])),
        with("permissions", json!(["all"])),
    ] {
        let answer = site.make(&noor, body).await;
        assert_code(&answer, StatusCode::BAD_REQUEST, "invalid_request");
    }
    // Nobody makes a token for someone else, not even with all permissions.
    for (field, value) in [
        ("person", json!("eva")),
        ("person_key", json!("eva")),
        ("kind", json!("admin")),
    ] {
        let answer = site.make(&noor, with(field, value)).await;
        assert_code(&answer, StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
    }
    assert!(site.list(&noor).await.is_empty());

    assert_eq!(
        site.make(&noor, good.clone()).await.status,
        StatusCode::CREATED
    );
    let again = site.make(&noor, good.clone()).await;
    assert_code(&again, StatusCode::CONFLICT, "name_taken");
    // The same name for someone else is fine.
    let eva = site.join(&noor, "eva", &["people:read"]).await;
    assert_eq!(site.make(&eva, good).await.status, StatusCode::CREATED);
}

#[sqlx::test(migrations = false)]
async fn nobody_makes_a_token_with_more_than_they_have(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join(&noor, "eva", &["people:read"]).await;
    let tom = site
        .join(&noor, "tom", &["people:read", "accounts:write"])
        .await;
    let body =
        |kind: &str, names: Value| json!({ "name": "x", "kind": kind, "permissions": names });

    for kind in ["person", "agent"] {
        let answer = site
            .make(&eva, body(kind, json!(["people:read", "people:write"])))
            .await;
        assert_code(&answer, StatusCode::FORBIDDEN, "more_than_you_have");
    }
    let answer = site
        .make(&eva, body("service", json!(["people:read"])))
        .await;
    assert_code(&answer, StatusCode::FORBIDDEN, "missing_permission");
    let answer = site
        .make(&tom, body("service", json!(["people:write"])))
        .await;
    assert_code(&answer, StatusCode::FORBIDDEN, "more_than_you_have");
    assert!(site.list(&noor).await.is_empty());

    let answer = site
        .make(&tom, body("service", json!(["people:read"])))
        .await;
    assert_eq!(answer.status, StatusCode::CREATED);
    assert_eq!(answer.body["token"]["person"], Value::Null);
    assert_eq!(answer.body["token"]["made_by"], "tom");
}

#[sqlx::test(migrations = false)]
async fn only_a_browser_makes_tokens(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let all = PRODUCT.permissions;
    let body = json!({ "name": "x", "kind": "person", "permissions": ["people:read"] });
    for (kind, key) in [
        (ActorKind::Person, Some("noor")),
        (ActorKind::Agent, Some("noor")),
        (ActorKind::Service, None),
    ] {
        let token = site.token(kind, key, all).await;
        let answer = site
            .with_token(&token, "PUT", "/v1/tokens", body.clone())
            .await;
        assert_code(&answer, StatusCode::FORBIDDEN, "session_required");
    }
    // A POST could store the secret, so there is none.
    let answer = site.send("POST", "/v1/tokens", &noor, body.clone()).await;
    assert_eq!(answer.status, StatusCode::METHOD_NOT_ALLOWED);
    // And no other site, and nobody without a session.
    let headers = [("sec-fetch-site", "cross-site"), ("cookie", noor.as_str())];
    let answer = send(&site.router, "PUT", "/v1/tokens", &headers, body.clone()).await;
    assert_code(&answer, StatusCode::FORBIDDEN, "cross_site");
    let answer = site.make("", body).await;
    assert_code(&answer, StatusCode::UNAUTHORIZED, "unauthorized");
    let made: i64 = sqlx::query_scalar("SELECT count(*) FROM tokens WHERE made_by IS NOT NULL")
        .fetch_one(&site.pool)
        .await
        .unwrap();
    assert_eq!(made, 0);
}

#[sqlx::test(migrations = false)]
async fn everyone_sees_their_own_and_managers_see_all(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join(&noor, "eva", &["people:read"]).await;
    let (_, script) = site.made(&eva, "script", "person", &["people:read"]).await;
    let (_, agent) = site.made(&eva, "agent", "agent", &["people:read"]).await;
    let (_, service) = site.made(&noor, "ci", "service", PRODUCT.permissions).await;
    let (_, manager) = site
        .made(&noor, "manager", "person", PRODUCT.permissions)
        .await;
    let (_, strong_agent) = site
        .made(&noor, "strong agent", "agent", PRODUCT.permissions)
        .await;
    site.sql(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_2', 'other');
         INSERT INTO people (id, workspace_id, key, name) VALUES ('per_2', 'wsp_2', 'eva', 'Eva');
         INSERT INTO tokens (id, workspace_id, name, hash, kind, person_key, permissions)
            VALUES ('tok_other', 'wsp_2', 'elsewhere', 'x', 'person', 'eva', '{people:read}');",
    )
    .await;

    let everything = ["agent", "ci", "manager", "script", "strong agent"];
    assert_eq!(names(&site.list(&noor).await), everything);
    assert_eq!(names(&site.list(&eva).await), ["agent", "script"]);
    for (token, expected) in [
        (&script, vec!["script"]),
        (&agent, vec!["agent"]),
        (&service, vec!["ci"]),
        (&strong_agent, vec!["strong agent"]),
        (&manager, everything.to_vec()),
    ] {
        let answer = site
            .with_token(token, "GET", "/v1/tokens", Value::Null)
            .await;
        assert_eq!(names(answer.body["items"].as_array().unwrap()), expected);
    }
    assert_code(
        &site.revoke(&noor, "tok_other").await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
}

#[sqlx::test(migrations = false)]
async fn revoking_what_is_not_yours_needs_permission(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join(&noor, "eva", &["people:read"]).await;
    let tom = site
        .join(&noor, "tom", &["people:read", "accounts:write"])
        .await;
    let (evas, evas_secret) = site.made(&eva, "script", "person", &["people:read"]).await;
    let (toms, _) = site.made(&tom, "script", "person", &["people:read"]).await;
    let (ci, _) = site.made(&noor, "ci", "service", &["people:read"]).await;
    let (strong, _) = site
        .made(&noor, "strong", "person", &["people:write"])
        .await;

    for id in [&toms, &ci, &strong] {
        let answer = site.revoke(&eva, id).await;
        assert_code(&answer, StatusCode::FORBIDDEN, "missing_permission");
    }
    let answer = site.revoke(&tom, &strong).await;
    assert_code(&answer, StatusCode::FORBIDDEN, "more_than_you_have");
    assert_eq!(site.list(&noor).await.len(), 4);
    for id in [&evas, &ci] {
        assert_eq!(site.revoke(&tom, id).await.status, StatusCode::NO_CONTENT);
    }
    assert_eq!(site.works(&evas_secret).await, STOPPED);
}

#[sqlx::test(migrations = false)]
async fn a_token_revokes_itself_and_nothing_else(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let (other, other_secret) = site.made(&noor, "other", "agent", &["people:read"]).await;
    let weak = &["people:read", "people:write"][..];
    // Eva has no account, and her tokens can still end themselves.
    for (kind, key, permissions, code) in [
        (ActorKind::Person, Some("noor"), weak, "missing_permission"),
        (ActorKind::Person, Some("eva"), weak, "missing_permission"),
        (
            ActorKind::Agent,
            Some("noor"),
            PRODUCT.permissions,
            "agent_not_allowed",
        ),
        (
            ActorKind::Service,
            None,
            PRODUCT.permissions,
            "person_required",
        ),
    ] {
        let token = site.token(kind, key, permissions).await;
        let answer = site.revoke_with(&token, &other).await;
        assert_code(&answer, StatusCode::FORBIDDEN, code);
        let id = site.id_of(&token).await;
        let answer = site.revoke_with(&token, &id).await;
        assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.body);
        assert_eq!(site.works(&token).await, STOPPED);
    }
    assert_eq!(site.works(&other_secret).await, WORKS);

    // Managing accounts includes this, for a personal token whose person has one.
    let eva = site
        .token(ActorKind::Person, Some("eva"), PRODUCT.permissions)
        .await;
    let answer = site.revoke_with(&eva, &other).await;
    assert_code(&answer, StatusCode::FORBIDDEN, "account_required");
    let weak = site
        .token(ActorKind::Person, Some("noor"), &["accounts:write"])
        .await;
    let answer = site.revoke_with(&weak, &other).await;
    assert_code(&answer, StatusCode::FORBIDDEN, "more_than_you_have");
    let manager = site
        .token(ActorKind::Person, Some("noor"), PRODUCT.permissions)
        .await;
    let answer = site.revoke_with(&manager, &other).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.body);
    assert_eq!(site.works(&other_secret).await, STOPPED);
}

#[sqlx::test(migrations = false)]
async fn a_token_follows_the_account_of_its_person(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let both = ["people:read", "people:write"];
    // From the command line, for someone without an account.
    let old = site.token(ActorKind::Person, Some("eva"), &both).await;
    let service = site.token(ActorKind::Service, None, &both).await;
    assert_eq!(site.permissions_of(&old).await, json!(both));

    let eva = site.join(&noor, "eva", &["people:read"]).await;
    assert_eq!(site.permissions_of(&old).await, json!(["people:read"]));
    let write = json!({ "name": "Tom" });
    let answer = site
        .with_token(&old, "PUT", "/v1/people/tom", write.clone())
        .await;
    assert_code(&answer, StatusCode::FORBIDDEN, "missing_permission");

    let (_, agent) = site.made(&eva, "agent", "agent", &["people:read"]).await;
    site.sql(
        "UPDATE local_accounts SET permissions = '{people:write}' WHERE permissions IS NOT NULL",
    )
    .await;
    assert_eq!(site.permissions_of(&agent).await, json!([]));
    assert_eq!(site.permissions_of(&old).await, json!(["people:write"]));
    let shown = site.list(&eva).await;
    let shown = shown.iter().find(|token| token["name"] == "agent").unwrap();
    assert_eq!(shown["permissions"], json!([]));
    // An account that gets more does not give more to a token.
    site.sql("UPDATE local_accounts SET permissions = NULL")
        .await;
    assert_eq!(site.permissions_of(&agent).await, json!(["people:read"]));
    assert_eq!(site.permissions_of(&service).await, json!(both));
}

#[sqlx::test(migrations = false)]
async fn removing_a_person_ends_their_tokens_and_no_others(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join(&noor, "eva", &["all"]).await;
    let (_, script) = site.made(&eva, "script", "person", &["people:read"]).await;
    let (_, agent) = site.made(&eva, "agent", "agent", &["people:read"]).await;
    let (_, service) = site.made(&eva, "ci", "service", &["people:read"]).await;
    let by_command = site
        .token(ActorKind::Person, Some("eva"), &["people:read"])
        .await;
    let (_, noors) = site.made(&noor, "script", "person", &["people:read"]).await;
    // Tom never had an account.
    let toms = site
        .token(ActorKind::Agent, Some("tom"), &["people:read"])
        .await;
    for token in [&script, &agent, &service, &by_command, &noors, &toms] {
        assert_eq!(site.works(token).await, WORKS);
    }

    assert_eq!(
        site.remove(&noor, "eva").await.status,
        StatusCode::NO_CONTENT
    );
    for token in [&script, &agent, &by_command] {
        assert_eq!(site.works(token).await, STOPPED);
    }
    for token in [&service, &noors, &toms] {
        assert_eq!(site.works(token).await, WORKS);
    }
    // The list still says who made the token of the service.
    let list = site.list(&noor).await;
    let ci = list.iter().find(|token| token["name"] == "ci").unwrap();
    assert_eq!(ci["made_by"], "eva");
    let details: Value =
        sqlx::query_scalar("SELECT details FROM audit_log WHERE action = 'account.removed'")
            .fetch_one(&site.pool)
            .await
            .unwrap();
    assert_eq!(details, json!({ "tokens_revoked": 3 }));

    // Coming back does not turn them on again.
    site.join(&noor, "eva", &["all"]).await;
    assert_eq!(site.works(&script).await, STOPPED);
}

#[sqlx::test(migrations = false)]
async fn a_token_made_during_a_removal_does_not_survive_it(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    for round in 0..5 {
        let eva = site.join(&noor, "eva", &["people:read"]).await;
        let body = json!({
            "name": format!("late {round}"), "kind": "person", "permissions": ["people:read"]
        });
        let (made, removed) = tokio::join!(site.make(&eva, body), site.remove(&noor, "eva"));
        assert_eq!(removed.status, StatusCode::NO_CONTENT);
        if let Some(secret) = made.body["secret"].as_str() {
            assert_eq!(site.works(secret).await, STOPPED);
        }
        assert!(site.list(&noor).await.is_empty());
    }
}

#[sqlx::test(migrations = false)]
async fn last_use_is_saved_once_an_hour_and_never_in_the_way(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let (_, secret) = site.made(&noor, "script", "person", &["people:read"]).await;
    let used_at = async || site.list(&noor).await[0]["last_used_at"].clone();
    let wait_until_used = async || {
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let age: Option<bool> = sqlx::query_scalar(
                "SELECT last_used_at > now() - interval '1 minute' FROM api_tokens",
            )
            .fetch_one(&site.pool)
            .await
            .unwrap();
            if age == Some(true) {
                return;
            }
        }
        panic!("the last use was not saved");
    };

    // The request does not wait for a lock on the token.
    let mut busy = site.pool.begin().await.unwrap();
    sqlx::query("UPDATE tokens SET name = name WHERE NOT is_session")
        .execute(&mut *busy)
        .await
        .unwrap();
    let answer = tokio::time::timeout(Duration::from_secs(2), site.works(&secret));
    assert_eq!(answer.await.unwrap(), WORKS);
    busy.rollback().await.unwrap();

    assert_eq!(site.works(&secret).await, WORKS);
    wait_until_used().await;
    let first = used_at().await;
    assert_eq!(site.works(&secret).await, WORKS);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(used_at().await, first);

    site.sql("UPDATE tokens SET last_used_at = now() - interval '61 minutes'")
        .await;
    assert_eq!(site.works(&secret).await, WORKS);
    wait_until_used().await;

    // The write fails and the request does not.
    site.sql(
        "UPDATE tokens SET last_used_at = NULL;
         ALTER TABLE tokens ADD CHECK (last_used_at IS NULL)",
    )
    .await;
    assert_eq!(site.works(&secret).await, WORKS);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(site.works(&secret).await, WORKS);
    assert_eq!(used_at().await, Value::Null);
}

#[sqlx::test(migrations = false)]
async fn no_secret_is_stored_and_the_audit_log_knows_every_token(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let headers = [
        SAME_SITE,
        ("cookie", noor.as_str()),
        ("idempotency-key", "same-key"),
    ];
    let body = json!({ "name": "script", "kind": "person", "permissions": ["people:read"] });
    let answer = send(&site.router, "PUT", "/v1/tokens", &headers, body.clone()).await;
    assert_eq!(answer.status, StatusCode::CREATED);
    let secret = answer.body["secret"].as_str().unwrap();
    let id = answer.body["token"]["id"].as_str().unwrap();
    // The answer is stored nowhere, so it cannot be asked for again.
    let again = send(&site.router, "PUT", "/v1/tokens", &headers, body).await;
    assert_code(&again, StatusCode::CONFLICT, "name_taken");
    assert_eq!(site.revoke(&noor, id).await.status, StatusCode::NO_CONTENT);

    let everything: String = sqlx::query_scalar(
        "SELECT concat((SELECT string_agg(k::text, ' ') FROM idempotency_keys k),
            (SELECT string_agg(t::text, ' ') FROM tokens t),
            (SELECT string_agg(l::text, ' ') FROM audit_log l))",
    )
    .fetch_one(&site.pool)
    .await
    .unwrap();
    assert!(everything.contains(id));
    assert!(!everything.contains(secret.trim_start_matches("polder_")));
    assert!(!everything.contains(PASSWORD));

    let log: Vec<(String, String, String, Value)> = sqlx::query_as(
        "SELECT person_key, action, target, details FROM audit_log
         WHERE action LIKE 'token.%' ORDER BY id",
    )
    .fetch_all(&site.pool)
    .await
    .unwrap();
    assert_eq!(log.len(), 2);
    let (who, action, target, details) = &log[0];
    assert_eq!(
        (who.as_str(), action.as_str(), target.as_str()),
        ("noor", "token.made", id)
    );
    assert_eq!(details["name"], "script");
    assert_eq!(details["permissions"], json!(["people:read"]));
    assert_eq!(log[1].1, "token.revoked");
    assert_eq!(log[1].2, id);
}
