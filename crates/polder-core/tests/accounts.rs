#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/site.rs"]
mod site;

use axum::http::StatusCode;
use common::PRODUCT;
use polder_core::auth::ActorKind;
use polder_testing::{Answer, send, token};
use serde_json::{Value, json};
use site::{PASSWORD, SAME_SITE, Site, cookies};
use sqlx::PgPool;

const NEW_PASSWORD: &str = "another fine password";

impl Site {
    /// Noor, with all permissions, and Eva and Tom without an account.
    async fn with_people(pool: PgPool) -> (Self, String) {
        let site = Self::new(pool).await;
        let noor = cookies(&site.set_up().await);
        for key in ["eva", "tom"] {
            let answer = site
                .send(
                    "PUT",
                    &format!("/v1/people/{key}"),
                    &noor,
                    json!({ "name": key }),
                )
                .await;
            assert_eq!(answer.status, StatusCode::OK);
        }
        (site, noor)
    }

    async fn make_link(&self, cookie: &str, key: &str, body: Value) -> Answer {
        let path = format!("/v1/people/{key}/sign-in-link");
        self.send("PUT", &path, cookie, body).await
    }

    async fn secret(&self, cookie: &str, key: &str, body: Value) -> String {
        let answer = self.make_link(cookie, key, body).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        answer.body["secret"].as_str().unwrap().to_owned()
    }

    async fn look_up(&self, secret: &str) -> Answer {
        let body = json!({ "secret": secret });
        self.send("POST", "/v1/sign-in-links/look-up", "", body)
            .await
    }

    async fn use_link(&self, secret: &str, password: &str) -> Answer {
        let body = json!({ "secret": secret, "password": password });
        self.send("POST", "/v1/sign-in-links/use", "", body).await
    }

    /// Returns the cookie of the new account.
    async fn join(&self, cookie: &str, key: &str, permissions: &[&str]) -> String {
        let body = json!({ "permissions": permissions });
        let secret = self.secret(cookie, key, body).await;
        let answer = self.use_link(&secret, PASSWORD).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        cookies(&answer)
    }

    async fn remove(&self, cookie: &str, key: &str) -> Answer {
        let path = format!("/v1/people/{key}/sign-in");
        self.send("DELETE", &path, cookie, Value::Null).await
    }

    async fn log_in_as(&self, key: &str, password: &str) -> StatusCode {
        let body = json!({ "key": key, "password": password });
        self.send("POST", "/v1/session", "", body).await.status
    }

    async fn session(&self, cookie: &str) -> StatusCode {
        let answer = self.send("GET", "/v1/session", cookie, Value::Null).await;
        answer.status
    }

    async fn change_password(&self, cookie: &str, current: &str, new: &str) -> Answer {
        let body = json!({ "current_password": current, "new_password": new });
        self.send("PUT", "/v1/session/password", cookie, body).await
    }

    async fn sign_in_of(&self, cookie: &str, key: &str) -> Value {
        let people = self.send("GET", "/v1/people", cookie, Value::Null).await;
        let people = people.body["items"].as_array().unwrap().clone();
        people.into_iter().find(|p| p["key"] == key).unwrap()
    }

    async fn workspace_id(&self) -> String {
        sqlx::query_scalar("SELECT id FROM workspaces WHERE name = 'acme'")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    async fn token(&self, kind: ActorKind, key: Option<&str>, permissions: &[&str]) -> String {
        let workspace = self.workspace_id().await;
        token(&self.pool, &workspace, kind, key, permissions).await
    }

    async fn with_token(&self, token: &str, method: &str, path: &str, body: Value) -> Answer {
        let token = format!("Bearer {token}");
        let headers = [("authorization", token.as_str())];
        send(&self.router, method, path, &headers, body).await
    }

    async fn sql(&self, sql: &'static str) {
        sqlx::raw_sql(sql).execute(&self.pool).await.unwrap();
    }
}

fn assert_code(answer: &Answer, status: StatusCode, code: &str) {
    assert_eq!(answer.status, status, "{}", answer.body);
    assert_eq!(answer.body["code"], code);
}

fn assert_not_valid(answer: &Answer) {
    assert_code(answer, StatusCode::NOT_FOUND, "not_found");
    assert_eq!(answer.body["title"], "This link does not work");
    assert!(!answer.headers.contains_key("set-cookie"));
}

#[sqlx::test(migrations = false)]
async fn an_invitation_makes_an_account_once(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    assert_eq!(site.sign_in_of(&noor, "noor").await["sign_in"], "active");
    let eva = site.sign_in_of(&noor, "eva").await;
    assert_eq!(eva["sign_in"], "none");
    assert_eq!(eva["link_expires_at"], Value::Null);

    let body = json!({ "permissions": ["people:read"] });
    let made = site.make_link(&noor, "eva", body).await;
    assert_eq!(made.headers["cache-control"], "no-store");
    let secret = made.body["secret"].as_str().unwrap();
    let eva = site.sign_in_of(&noor, "eva").await;
    assert_eq!(eva["sign_in"], "invited");
    assert_eq!(eva["link_expires_at"], made.body["expires_at"]);

    let shown = site.look_up(secret).await;
    let expected = json!({
        "workspace": { "name": "acme" },
        "person": { "key": "eva", "name": "eva" },
        "is_reset": false,
        "expires_at": made.body["expires_at"],
    });
    assert_eq!(shown.body, expected);

    // A password that is refused does not use up the link.
    for password in ["elevenchars".to_owned(), "x".repeat(201)] {
        let answer = site.use_link(secret, &password).await;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST);
        assert!(!answer.text.contains(&password));
    }
    let answer = site.use_link(secret, NEW_PASSWORD).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.body["person"]["key"], "eva");
    assert_eq!(answer.body["permissions"], json!(["people:read"]));
    let eva = cookies(&answer);
    assert_eq!(site.sign_in_of(&eva, "eva").await["sign_in"], "active");
    assert_eq!(site.log_in_as("eva", NEW_PASSWORD).await, StatusCode::OK);

    assert_not_valid(&site.use_link(secret, "yet another password").await);
    assert_not_valid(&site.look_up(secret).await);
    assert_eq!(site.log_in_as("eva", NEW_PASSWORD).await, StatusCode::OK);
    // Making the account does not end the session of who invited her.
    assert_eq!(site.session(&noor).await, StatusCode::OK);
}

#[sqlx::test(migrations = false)]
async fn every_link_that_does_not_work_gets_the_same_answer(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let all = json!({ "permissions": ["all"] });

    let used = site.secret(&noor, "eva", all.clone()).await;
    site.use_link(&used, PASSWORD).await;
    let replaced = site.secret(&noor, "tom", all.clone()).await;
    let withdrawn = site.secret(&noor, "tom", all.clone()).await;
    // The new link replaced the old one.
    assert_not_valid(&site.look_up(&replaced).await);
    assert_eq!(site.look_up(&withdrawn).await.status, StatusCode::OK);
    let path = "/v1/people/tom/sign-in-link";
    let answer = site.send("DELETE", path, &noor, Value::Null).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    let again = site.send("DELETE", path, &noor, Value::Null).await;
    assert_code(&again, StatusCode::NOT_FOUND, "not_found");

    let unknown = site.use_link("polder_00", NEW_PASSWORD).await;
    assert_not_valid(&unknown);
    for secret in [&used, &replaced, &withdrawn] {
        let answer = site.use_link(secret, NEW_PASSWORD).await;
        assert_eq!(answer.status, unknown.status);
        assert_eq!(answer.text, unknown.text);
    }

    let expired = site.secret(&noor, "tom", all).await;
    let lasts_a_week: bool = sqlx::query_scalar(
        "SELECT expires_at BETWEEN now() + interval '6 days' AND now() + interval '7 days'
         FROM sign_in_links",
    )
    .fetch_one(&site.pool)
    .await
    .unwrap();
    assert!(lasts_a_week);
    site.sql("UPDATE sign_in_links SET expires_at = now() - interval '1 second'")
        .await;
    for answer in [
        site.use_link(&expired, NEW_PASSWORD).await,
        site.look_up(&expired).await,
    ] {
        assert_eq!(answer.status, unknown.status);
        assert_eq!(answer.text, unknown.text);
    }
    assert_eq!(site.sign_in_of(&noor, "tom").await["sign_in"], "none");
}

#[sqlx::test(migrations = false)]
async fn only_one_of_two_uses_at_once_wins(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let body = json!({ "permissions": ["people:read"] });
    let invitation = site.secret(&noor, "eva", body).await;
    // The first round makes the account and the second sets a new password.
    for round in 0..2 {
        let secret = match round {
            0 => invitation.clone(),
            _ => site.secret(&noor, "eva", json!({})).await,
        };
        let passwords = [
            format!("first password {round}"),
            format!("second one {round}"),
        ];
        let (a, b) = tokio::join!(
            site.use_link(&secret, &passwords[0]),
            site.use_link(&secret, &passwords[1])
        );
        let (won, lost) = match a.status {
            StatusCode::OK => (0, b),
            _ => (1, a),
        };
        assert_not_valid(&lost);
        assert_eq!(site.log_in_as("eva", &passwords[won]).await, StatusCode::OK);
        assert_eq!(
            site.log_in_as("eva", &passwords[1 - won]).await,
            StatusCode::UNAUTHORIZED
        );
    }
}

#[sqlx::test(migrations = false)]
async fn a_reset_ends_every_session_and_keeps_the_permissions(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let first = site.join(&noor, "eva", &["people:read"]).await;
    let body = json!({ "key": "eva", "password": PASSWORD });
    let second = cookies(&site.send("POST", "/v1/session", "", body).await);

    let refused = site
        .make_link(&noor, "eva", json!({ "permissions": ["all"] }))
        .await;
    assert_code(&refused, StatusCode::CONFLICT, "has_account");
    let secret = site.secret(&noor, "eva", json!({})).await;
    let eva = site.sign_in_of(&noor, "eva").await;
    assert_eq!(eva["sign_in"], "active");
    assert!(eva["link_expires_at"].is_string());
    assert_eq!(site.look_up(&secret).await.body["is_reset"], true);
    // Nothing changes until the link is used.
    assert_eq!(site.session(&first).await, StatusCode::OK);

    let answer = site.use_link(&secret, NEW_PASSWORD).await;
    assert_eq!(answer.body["permissions"], json!(["people:read"]));
    assert_eq!(site.session(&first).await, StatusCode::UNAUTHORIZED);
    assert_eq!(site.session(&second).await, StatusCode::UNAUTHORIZED);
    assert_eq!(site.session(&cookies(&answer)).await, StatusCode::OK);
    assert_eq!(site.session(&noor).await, StatusCode::OK);
    assert_eq!(
        site.log_in_as("eva", PASSWORD).await,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrations = false)]
async fn a_reset_link_never_makes_an_account(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    site.join(&noor, "eva", &["people:read"]).await;
    let secret = site.secret(&noor, "eva", json!({})).await;
    // Cannot happen through the API, because removing also deletes the link.
    site.sql(
        "DELETE FROM local_accounts WHERE person_id = (SELECT id FROM people WHERE key = 'eva')",
    )
    .await;
    assert_not_valid(&site.use_link(&secret, NEW_PASSWORD).await);
    assert_ne!(site.sign_in_of(&noor, "eva").await["sign_in"], "active");
}

#[sqlx::test(migrations = false)]
async fn signing_in_during_a_reset_does_not_survive_it(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    site.join(&noor, "eva", &["people:read"]).await;
    let mut reset = site.pool.begin().await.unwrap();
    sqlx::query("UPDATE local_accounts SET password_hash = 'new' WHERE permissions IS NOT NULL")
        .execute(&mut *reset)
        .await
        .unwrap();
    // The old password is still right when it is checked, and no longer after.
    let finish = async {
        let mut is_waiting = false;
        while !is_waiting {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            is_waiting = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock')",
            )
            .fetch_one(&site.pool)
            .await
            .unwrap();
        }
        reset.commit().await.unwrap();
    };
    let (status, ()) = tokio::join!(site.log_in_as("eva", PASSWORD), finish);
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = false)]
async fn managing_accounts_needs_its_own_permission_and_a_person(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let tom = site
        .join(&noor, "tom", &["people:read", "people:write"])
        .await;
    let agent = site
        .token(ActorKind::Agent, Some("noor"), PRODUCT.permissions)
        .await;
    let service = site
        .token(ActorKind::Service, None, PRODUCT.permissions)
        .await;
    let weak = site
        .token(ActorKind::Person, Some("noor"), &["people:write"])
        .await;
    // This token can do more than Tom's account.
    let strong = site
        .token(ActorKind::Person, Some("tom"), PRODUCT.permissions)
        .await;
    // Eva has a token but no account.
    let eva = site
        .token(ActorKind::Person, Some("eva"), PRODUCT.permissions)
        .await;

    let body = json!({ "permissions": ["people:read"] });
    for (method, path, body) in [
        ("PUT", "/v1/people/eva/sign-in-link", body),
        ("DELETE", "/v1/people/eva/sign-in-link", Value::Null),
        ("DELETE", "/v1/people/tom/sign-in", Value::Null),
    ] {
        let answer = site.send(method, path, &tom, body.clone()).await;
        assert_code(&answer, StatusCode::FORBIDDEN, "missing_permission");
        for (token, code) in [
            (&agent, "agent_not_allowed"),
            (&service, "person_required"),
            (&weak, "missing_permission"),
            (&strong, "more_than_you_have"),
            (&eva, "account_required"),
        ] {
            let answer = site.with_token(token, method, path, body.clone()).await;
            assert_code(&answer, StatusCode::FORBIDDEN, code);
        }
    }
    let links: i64 = sqlx::query_scalar("SELECT count(*) FROM sign_in_links")
        .fetch_one(&site.pool)
        .await
        .unwrap();
    assert_eq!(links, 0);
    assert_eq!(site.session(&tom).await, StatusCode::OK);
}

#[sqlx::test(migrations = false)]
async fn nobody_reaches_more_permissions_than_they_have(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site
        .join(&noor, "eva", &["people:read", "accounts:write"])
        .await;
    let refused = |answer: &Answer| {
        assert_code(answer, StatusCode::FORBIDDEN, "more_than_you_have");
    };

    for permissions in [json!(["all"]), json!(["people:read", "people:write"])] {
        let body = json!({ "permissions": permissions });
        refused(&site.make_link(&eva, "tom", body).await);
    }
    // Noor has all permissions.
    refused(&site.make_link(&eva, "noor", json!({})).await);
    refused(&site.remove(&eva, "noor").await);
    // A list with every name is still less than all, which includes later ones.
    site.sql(
        "UPDATE local_accounts SET permissions = '{people:read,people:write,accounts:write}'
         WHERE permissions IS NOT NULL",
    )
    .await;
    refused(&site.make_link(&eva, "noor", json!({})).await);
    site.sql(
        "UPDATE local_accounts SET permissions = '{people:read,accounts:write}'
         WHERE permissions IS NOT NULL",
    )
    .await;

    // An open invitation with more permissions is not hers to change either.
    let secret = site
        .secret(&noor, "tom", json!({ "permissions": ["all"] }))
        .await;
    let body = json!({ "permissions": ["people:read"] });
    refused(&site.make_link(&eva, "tom", body.clone()).await);
    let path = "/v1/people/tom/sign-in-link";
    refused(&site.send("DELETE", path, &eva, Value::Null).await);
    assert_eq!(site.look_up(&secret).await.status, StatusCode::OK);
    site.send("DELETE", path, &noor, Value::Null).await;

    // What she has herself, she can give and take.
    let tom = site.join(&eva, "tom", &["people:read"]).await;
    assert_eq!(site.session(&tom).await, StatusCode::OK);
    assert_eq!(
        site.remove(&eva, "tom").await.status,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test(migrations = false)]
async fn a_link_says_what_is_wrong_with_it(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    for body in [
        json!({}),
        json!({ "permissions": [] }),
        json!({ "permissions": ["people:fly"] }),
        json!({ "permissions": ["all", "people:read"] }),
    ] {
        let answer = site.make_link(&noor, "eva", body).await;
        assert_code(&answer, StatusCode::BAD_REQUEST, "invalid_request");
    }
    let body = json!({ "permissions": ["all"] });
    let answer = site.make_link(&noor, "ghost", body).await;
    assert_code(&answer, StatusCode::NOT_FOUND, "not_found");
    let answer = site.remove(&noor, "eva").await;
    assert_code(&answer, StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = false)]
async fn another_workspace_is_out_of_reach(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    site.sql(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_2', 'other');
         INSERT INTO people (id, workspace_id, key, name) VALUES
            ('per_2', 'wsp_2', 'ada', 'Ada'), ('per_3', 'wsp_2', 'eva', 'Other Eva');
         INSERT INTO local_accounts (person_id, password_hash)
            SELECT unnest('{per_2,per_3}'::text[]), password_hash FROM local_accounts;",
    )
    .await;
    let answer = site.make_link(&noor, "ada", json!({})).await;
    assert_code(&answer, StatusCode::NOT_FOUND, "not_found");
    let answer = site.remove(&noor, "ada").await;
    assert_code(&answer, StatusCode::NOT_FOUND, "not_found");

    // The same key in the other workspace keeps its session and its account.
    let body = json!({ "key": "eva", "password": PASSWORD, "workspace": "other" });
    let other = cookies(&site.send("POST", "/v1/session", "", body).await);
    site.join(&noor, "eva", &["people:read"]).await;
    assert_eq!(
        site.remove(&noor, "eva").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(site.session(&other).await, StatusCode::OK);

    // An account elsewhere does not count as someone who stays here.
    let answer = site.remove(&noor, "noor").await;
    assert_code(&answer, StatusCode::CONFLICT, "last_account");
}

#[sqlx::test(migrations = false)]
async fn removing_ends_everything_but_keeps_the_person(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join(&noor, "eva", &["all"]).await;
    let reset = site.secret(&noor, "eva", json!({})).await;
    let made_by_eva = site
        .secret(&eva, "tom", json!({ "permissions": ["all"] }))
        .await;

    assert_eq!(
        site.remove(&noor, "eva").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(site.session(&eva).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        site.log_in_as("eva", PASSWORD).await,
        StatusCode::UNAUTHORIZED
    );
    assert_not_valid(&site.use_link(&reset, NEW_PASSWORD).await);
    assert_not_valid(&site.use_link(&made_by_eva, NEW_PASSWORD).await);
    let eva = site.sign_in_of(&noor, "eva").await;
    assert_eq!(eva["sign_in"], "none");
    assert_eq!(eva["link_expires_at"], Value::Null);
    // She can come back later, with other permissions.
    site.join(&noor, "eva", &["people:read"]).await;
}

#[sqlx::test(migrations = false)]
async fn someone_with_all_permissions_always_stays(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let answer = site.remove(&noor, "noor").await;
    assert_code(&answer, StatusCode::CONFLICT, "last_account");
    // Someone who manages fewer permissions could never give them all back.
    site.join(&noor, "tom", &["accounts:write"]).await;
    let answer = site.remove(&noor, "noor").await;
    assert_code(&answer, StatusCode::CONFLICT, "last_account");

    let eva = site.join(&noor, "eva", &["all"]).await;
    // Both remove the other at the same time.
    let (a, b) = tokio::join!(site.remove(&noor, "eva"), site.remove(&eva, "noor"));
    let removed = [a.status, b.status]
        .iter()
        .filter(|status| **status == StatusCode::NO_CONTENT)
        .count();
    assert_eq!(removed, 1, "{} {}", a.body, b.body);
    let left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM local_accounts WHERE permissions IS NULL")
            .fetch_one(&site.pool)
            .await
            .unwrap();
    assert_eq!(left, 1);
}

#[sqlx::test(migrations = false)]
async fn changing_a_password_ends_the_other_sessions(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join(&noor, "eva", &["all"]).await;
    let other = cookies(&site.log_in("", PASSWORD).await);
    // Made by Eva, for when Noor forgot her password.
    let reset = site.secret(&eva, "noor", json!({})).await;

    let wrong = site
        .change_password(&noor, "wrong horse battery", NEW_PASSWORD)
        .await;
    assert_code(&wrong, StatusCode::FORBIDDEN, "wrong_password");
    let short = site.change_password(&noor, PASSWORD, "elevenchars").await;
    assert_code(&short, StatusCode::BAD_REQUEST, "invalid_request");
    assert_eq!(site.session(&other).await, StatusCode::OK);

    let answer = site.change_password(&noor, PASSWORD, NEW_PASSWORD).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT, "{}", answer.body);
    assert_eq!(site.session(&noor).await, StatusCode::OK);
    assert_eq!(site.session(&other).await, StatusCode::UNAUTHORIZED);
    assert_eq!(site.session(&eva).await, StatusCode::OK);
    assert_not_valid(&site.look_up(&reset).await);
    assert_eq!(
        site.log_in_as("noor", PASSWORD).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(site.log_in_as("noor", NEW_PASSWORD).await, StatusCode::OK);
}

#[sqlx::test(migrations = false)]
async fn only_a_browser_can_change_a_password_and_guesses_are_limited(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let body = json!({ "current_password": PASSWORD, "new_password": NEW_PASSWORD });
    for kind in [ActorKind::Person, ActorKind::Agent] {
        let token = site.token(kind, Some("noor"), PRODUCT.permissions).await;
        let answer = site
            .with_token(&token, "PUT", "/v1/session/password", body.clone())
            .await;
        assert_code(&answer, StatusCode::FORBIDDEN, "session_required");
    }
    for _ in 0..10 {
        let answer = site
            .change_password(&noor, "wrong horse battery", NEW_PASSWORD)
            .await;
        assert_code(&answer, StatusCode::FORBIDDEN, "wrong_password");
    }
    let answer = site.change_password(&noor, PASSWORD, NEW_PASSWORD).await;
    assert_code(&answer, StatusCode::TOO_MANY_REQUESTS, "too_many_tries");
    assert!(answer.headers.contains_key("retry-after"));
}

#[sqlx::test(migrations = false)]
async fn a_token_is_the_way_back_in_for_the_only_account(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    // A stolen session must not get around the current password.
    let answer = site.make_link(&noor, "noor", json!({})).await;
    assert_code(&answer, StatusCode::BAD_REQUEST, "invalid_request");

    let path = "/v1/people/noor/sign-in-link";
    let token = site
        .token(ActorKind::Person, Some("noor"), &["accounts:write"])
        .await;
    let answer = site.with_token(&token, "PUT", path, json!({})).await;
    assert_code(&answer, StatusCode::FORBIDDEN, "more_than_you_have");

    let token = site
        .token(ActorKind::Person, Some("noor"), PRODUCT.permissions)
        .await;
    let answer = site.with_token(&token, "PUT", path, json!({})).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    let secret = answer.body["secret"].as_str().unwrap();
    let answer = site.use_link(secret, NEW_PASSWORD).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(site.session(&noor).await, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = false)]
async fn a_stranger_cannot_block_a_link_or_use_one_from_another_site(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let secret = site
        .secret(&noor, "eva", json!({ "permissions": ["people:read"] }))
        .await;
    let body = json!({ "secret": secret, "password": NEW_PASSWORD });
    for (path, body) in [
        ("/v1/sign-in-links/look-up", json!({ "secret": secret })),
        ("/v1/sign-in-links/use", body),
    ] {
        for headers in [vec![], vec![("sec-fetch-site", "cross-site")]] {
            let answer = send(&site.router, "POST", path, &headers, body.clone()).await;
            assert_code(&answer, StatusCode::FORBIDDEN, "cross_site");
        }
    }
    for _ in 0..5 {
        assert_not_valid(&site.look_up("polder_guess").await);
        assert_not_valid(&site.use_link("polder_guess", NEW_PASSWORD).await);
    }
    for answer in [
        site.look_up("polder_guess").await,
        site.use_link("polder_guess", NEW_PASSWORD).await,
    ] {
        assert_code(&answer, StatusCode::TOO_MANY_REQUESTS, "too_many_tries");
    }
    assert_eq!(site.look_up(&secret).await.status, StatusCode::OK);
    let answer = site.use_link(&secret, NEW_PASSWORD).await;
    assert_eq!(answer.status, StatusCode::OK);
}

#[sqlx::test(migrations = false)]
async fn a_session_follows_the_account(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join(&noor, "eva", &["people:read"]).await;
    // Like a session from before a new version added a permission.
    site.sql("UPDATE tokens SET permissions = '{people:read}'")
        .await;
    let session = site.send("GET", "/v1/session", &noor, Value::Null).await;
    assert_eq!(session.body["permissions"], json!(PRODUCT.permissions));

    site.sql(
        "UPDATE local_accounts SET permissions = '{people:write}' WHERE permissions IS NOT NULL",
    )
    .await;
    let session = site.send("GET", "/v1/session", &eva, Value::Null).await;
    assert_eq!(session.body["permissions"], json!(["people:write"]));
    // Also when the session itself was not ended.
    site.sql("DELETE FROM local_accounts WHERE permissions IS NOT NULL")
        .await;
    assert_eq!(site.session(&eva).await, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = false)]
async fn no_secret_is_stored_and_the_audit_log_says_who_did_what(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let send_with_key = async |method: &str, path: &str, cookie: &str, body: Value| {
        let headers = [
            SAME_SITE,
            ("cookie", cookie),
            ("idempotency-key", "same-key"),
        ];
        let answer = send(&site.router, method, path, &headers, body).await;
        assert!(answer.status.is_success(), "{path} {}", answer.body);
        answer
    };
    let path = "/v1/people/eva/sign-in-link";
    let invite = json!({ "permissions": ["people:read"] });
    let first = send_with_key("PUT", path, &noor, invite.clone()).await;
    // The same key makes a new link, because the first is stored nowhere.
    let second = send_with_key("PUT", path, &noor, invite).await;
    let secrets = [&first, &second].map(|a| a.body["secret"].as_str().unwrap().to_owned());
    assert_ne!(secrets[0], secrets[1]);
    let look_up = json!({ "secret": secrets[1] });
    send_with_key("POST", "/v1/sign-in-links/look-up", "", look_up).await;
    let body = json!({ "secret": secrets[1], "password": NEW_PASSWORD });
    let eva = send_with_key("POST", "/v1/sign-in-links/use", "", body).await;
    let changed = json!({ "current_password": NEW_PASSWORD, "new_password": PASSWORD });
    send_with_key("PUT", "/v1/session/password", &cookies(&eva), changed).await;
    let reset = send_with_key("PUT", path, &noor, json!({})).await;
    let reset = reset.body["secret"].as_str().unwrap();
    send_with_key("DELETE", path, &noor, Value::Null).await;
    let reset_again = send_with_key("PUT", path, &noor, json!({})).await;
    let reset_again = reset_again.body["secret"].as_str().unwrap();
    assert_eq!(
        site.use_link(reset_again, NEW_PASSWORD).await.status,
        StatusCode::OK
    );
    send_with_key("DELETE", "/v1/people/eva/sign-in", &noor, Value::Null).await;
    // One more, so that there is a link in the table.
    let open = site
        .secret(&noor, "tom", json!({ "permissions": ["all"] }))
        .await;

    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM idempotency_keys")
        .fetch_one(&site.pool)
        .await
        .unwrap();
    assert_eq!(stored, 0);
    let everything: String = sqlx::query_scalar(
        "SELECT concat((SELECT string_agg(l::text, ' ') FROM sign_in_links l),
            (SELECT string_agg(a::text, ' ') FROM local_accounts a),
            (SELECT string_agg(t::text, ' ') FROM tokens t),
            (SELECT string_agg(l::text, ' ') FROM audit_log l))",
    )
    .fetch_one(&site.pool)
    .await
    .unwrap();
    assert!(everything.contains("invitation.made"));
    for secret in [
        &secrets[0],
        &secrets[1],
        reset,
        reset_again,
        &open,
        PASSWORD,
        NEW_PASSWORD,
    ] {
        assert!(!everything.contains(secret));
        assert!(!everything.contains(secret.trim_start_matches("polder_")));
    }

    let log: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT person_key, action, target FROM audit_log
         WHERE action NOT IN ('session.started', 'setup.done', 'person.saved') ORDER BY id",
    )
    .fetch_all(&site.pool)
    .await
    .unwrap();
    let expected = [
        ("noor", "invitation.made", "eva"),
        ("noor", "invitation.made", "eva"),
        ("eva", "account.made", "eva"),
        ("eva", "password.changed", "eva"),
        ("noor", "password_link.made", "eva"),
        ("noor", "link.withdrawn", "eva"),
        ("noor", "password_link.made", "eva"),
        ("eva", "password.reset", "eva"),
        ("noor", "account.removed", "eva"),
        ("noor", "invitation.made", "tom"),
    ]
    .map(|(who, what, whom)| (who.to_owned(), what.to_owned(), whom.to_owned()));
    assert_eq!(log, expected);
    let details: Value = sqlx::query_scalar(
        "SELECT details FROM audit_log WHERE action = 'invitation.made' ORDER BY id LIMIT 1",
    )
    .fetch_one(&site.pool)
    .await
    .unwrap();
    assert_eq!(details["permissions"], json!(["people:read"]));
}
