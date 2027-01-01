//! Signing up and in with GitHub, with a GitHub of our own.

use axum::http::StatusCode;
use polder_testing::Answer;
use serde_json::{Value, json};
use sqlx::{PgPool, migrate::Migrator};

use crate::{
    fake_github::{CLIENT_SECRET, TOKEN},
    product::WORK,
    world::{Browser, Server, assert_code},
};

async fn finish(browser: &Browser, hub: &Server, back: Value) -> Answer {
    browser.send(hub, "POST", "/v1/login/finish", back).await
}

fn assert_ok(answer: &Answer) -> &Value {
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    &answer.body
}

async fn count(hub: &Server) -> String {
    hub.text(
        "SELECT concat_ws(' ', (SELECT count(*) FROM organisations),
            (SELECT count(*) FROM people), (SELECT count(*) FROM local_accounts),
            (SELECT count(*) FROM linked_accounts))",
    )
    .await
}

#[sqlx::test(migrations = false)]
async fn someone_new_gets_a_organisation_and_opens_a_product(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let work = Server::product(&pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    let setup = noor.get(&hub, "/v1/setup").await;
    assert_eq!(
        setup,
        json!({ "needed": false, "sign_up": true, "provider": { "kind": "github", "name": "GitHub" } })
    );
    let start = json!({ "return_to": "/authorize?client_id=work" });
    let answer = noor.sign_up_as(&hub, 1, "Noor-Dev", start).await;
    let body = assert_ok(&answer);
    assert_eq!(body["is_new"], true);
    assert_eq!(body["return_to"], "/authorize?client_id=work");
    assert_eq!(
        body["person"],
        json!({ "key": "noor-dev", "name": "Noor-Dev" })
    );
    assert_eq!(body["organisation"]["name"], "Noor-Dev");
    let permissions = body["permissions"].as_array().unwrap();
    assert_eq!(permissions.len(), polder_hub::PRODUCT.permissions.len());
    assert!(noor.is_in(&hub).await);
    let answer = noor.sign_in(&work, &hub).await;
    assert_eq!(assert_ok(&answer)["session"]["person"]["key"], "noor-dev");
}

#[sqlx::test(migrations = false)]
async fn only_the_id_says_who_someone_is(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    Browser::default()
        .sign_up_as(&hub, 1, "noor", json!({}))
        .await;
    for login in ["noor", "renamed"] {
        let answer = Browser::default()
            .sign_up_as(&hub, 1, login, json!({}))
            .await;
        let body = assert_ok(&answer);
        assert_eq!(body["is_new"], false);
        assert_eq!(body["person"]["key"], "noor");
        assert_eq!(body["organisation"]["name"], "noor");
    }
    assert_eq!(count(&hub).await, "1 1 1 1");
    // Somebody else took the old login.
    let answer = Browser::default()
        .sign_up_as(&hub, 2, "Noor", json!({}))
        .await;
    let body = assert_ok(&answer);
    assert_eq!(body["is_new"], true);
    assert_eq!(body["organisation"]["name"], "Noor 2");
    assert_eq!(count(&hub).await, "2 2 2 2");
}

#[sqlx::test(migrations = false)]
async fn forms_sent_at_the_same_time_make_no_duplicates(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    // One new person twice, then two people with one name.
    for (ids, both_in) in [([1, 1], true), ([2, 3], false)] {
        let login = format!("noor{}", ids[0]);
        let (first, second) = (Browser::default(), Browser::default());
        let (a, b) = tokio::join!(
            first.github(&hub, ids[0], &login, json!({})),
            second.github(&hub, ids[1], &login, json!({})),
        );
        let (a, b) = tokio::join!(
            first.name_organisation(&hub, &assert_ok(&a)["organisation_needed"], &login),
            second.name_organisation(&hub, &assert_ok(&b)["organisation_needed"], &login),
        );
        match both_in {
            true => {
                assert_ok(&a);
                assert_ok(&b);
            }
            false => {
                let (made, refused) = if a.status == StatusCode::OK {
                    (a, b)
                } else {
                    (b, a)
                };
                assert_ok(&made);
                assert_code(&refused, "name_taken");
            }
        }
    }
    assert_eq!(count(&hub).await, "2 2 2 2");
}

#[sqlx::test(migrations = false)]
async fn a_name_that_does_not_fit_can_be_corrected(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let noor = Browser::default();
    let answer = noor.github(&hub, 1, "noor", json!({})).await;
    let needed = &assert_ok(&answer)["organisation_needed"];
    for name in ["", "  ", &"x".repeat(101)] {
        let answer = noor.name_organisation(&hub, needed, name).await;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST);
        assert_code(&answer, "invalid_request");
    }
    assert_eq!(count(&hub).await, "0 0 0 0");
    let name = "é".repeat(100);
    let answer = noor
        .name_organisation(&hub, needed, &format!(" {name} "))
        .await;
    assert_eq!(assert_ok(&answer)["organisation"]["name"], name);

    for name in ["  ", &"x".repeat(101)] {
        let body = json!({ "name": name });
        let answer = noor.send(&hub, "PUT", "/v1/workspaces/team", body).await;
        assert_code(&answer, "invalid_request");
    }
    let workspaces = "SELECT string_agg(key, ',') FROM workspaces";
    assert_eq!(hub.text(workspaces).await, "general");
}

#[sqlx::test(migrations = false)]
async fn blocked_and_closed_get_nothing(pool: PgPool) {
    let mut hub = Server::open_hub(&pool).await;
    Browser::default()
        .sign_up_as(&hub, 1, "noor", json!({}))
        .await;
    hub.sql("INSERT INTO blocked_people (person_id) SELECT id FROM people")
        .await;
    let theirs = Browser::default();
    let answer = theirs.sign_up_as(&hub, 1, "noor", json!({})).await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_code(&answer, "no_access");
    assert!(!theirs.is_in(&hub).await);

    // The same settings, with sign-up closed.
    hub.close_sign_up().await;
    let answer = Browser::default()
        .sign_up_as(&hub, 2, "eva", json!({}))
        .await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_code(&answer, "sign_up_closed");
    assert_eq!(count(&hub).await, "1 1 1 1");
}

#[sqlx::test(migrations = false)]
async fn an_invitation_joins_once_with_its_permissions(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let noor = Browser::default();
    noor.sign_up_as(&hub, 1, "noor", json!({})).await;
    let secret = noor.invitation(&hub, "eva", "member").await;

    let eva = Browser::default();
    let answer = eva.join(&hub, &secret, "eva-gh").await;
    let body = assert_ok(&answer);
    assert_eq!(body["is_new"], true);
    assert_eq!(body["organisation"]["name"], "noor");
    assert_eq!(body["person"]["key"], "eva");
    assert_eq!(body["permissions"], json!(["products:use"]));

    // Used up, also for who is new and for who has an account.
    for login in ["kim", "eva-gh"] {
        let answer = Browser::default().join(&hub, &secret, login).await;
        assert_code(&answer, "not_found");
    }
    assert_eq!(count(&hub).await, "1 2 2 2");
}

#[sqlx::test(migrations = false)]
async fn signing_in_again_replaces_the_session_of_this_browser(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let noor = Browser::default();
    noor.sign_up_as(&hub, 1, "noor", json!({})).await;
    let open = "SELECT count(*)::text FROM tokens WHERE is_session AND revoked_at IS NULL";
    assert_eq!(hub.text(open).await, "1");
    // Another browser keeps its own.
    Browser::default()
        .sign_up_as(&hub, 1, "noor", json!({}))
        .await;
    assert_eq!(hub.text(open).await, "2");

    assert_ok(&noor.sign_up_as(&hub, 1, "noor", json!({})).await);
    assert_eq!(hub.text(open).await, "2");
    assert!(noor.is_in(&hub).await);

    // A sign-in that is refused leaves it.
    hub.github.set_down(true);
    let answer = noor.sign_up_as(&hub, 1, "noor", json!({})).await;
    assert_code(&answer, "provider_unavailable");
    assert!(noor.is_in(&hub).await);
}

#[sqlx::test(migrations = false)]
async fn an_expired_invitation_makes_nothing(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let noor = Browser::default();
    noor.sign_up_as(&hub, 1, "noor", json!({})).await;
    let secret = noor.invitation(&hub, "eva", "member").await;
    hub.sql("UPDATE sign_in_links SET expires_at = now() - interval '1 second'")
        .await;
    let answer = Browser::default().join(&hub, &secret, "eva").await;
    assert_code(&answer, "not_found");
    assert_eq!(count(&hub).await, "1 2 1 1");
}

#[sqlx::test(migrations = false)]
async fn someone_with_an_account_accepts_and_switches_between_organisations(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let work = Server::product(&pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.sign_up_as(&hub, 1, "noor", json!({})).await;
    let sam = Browser::default();
    sam.sign_up_as(&hub, 3, "sam", json!({})).await;
    let secret = noor.invitation(&hub, "sam-too", "member").await;

    // Signed in already, in an organisation of their own.
    let start = json!({ "invitation": secret });
    let answer = sam.sign_up_as(&hub, 3, "sam", start).await;
    let body = assert_ok(&answer);
    assert_eq!(body["organisation"]["name"], "noor");
    assert_eq!(body["person"]["key"], "sam-too");

    let organisations = sam.get(&hub, "/v1/session/organisations").await;
    let names = |current: &str| {
        let items = ["noor", "sam"].map(|name| json!({ "name": name, "current": name == current }));
        json!({ "items": items, "next_cursor": null })
    };
    assert_eq!(organisations, names("noor"));
    // Signing in goes to the organisation that was used last.
    let again = Browser::default();
    let answer = again.sign_up_as(&hub, 3, "sam", json!({})).await;
    assert_eq!(assert_ok(&answer)["organisation"]["name"], "noor");

    let body = json!({ "organisation": "sam" });
    let before = hub
        .text("SELECT count(*)::text FROM tokens WHERE revoked_at IS NULL")
        .await;
    let session = sam.ok(&hub, "PUT", "/v1/session/organisation", body).await;
    assert_eq!(session["person"]["key"], "sam");
    assert_eq!(
        sam.get(&hub, "/v1/session/organisations").await,
        names("sam")
    );
    let after = hub
        .text("SELECT count(*)::text FROM tokens WHERE revoked_at IS NULL")
        .await;
    assert_eq!(after, before, "the old session ends");
    let answer = sam.sign_in(&work, &hub).await;
    assert_eq!(answer.body["session"]["organisation"]["name"], "sam");
    let answer = Browser::default()
        .sign_up_as(&hub, 3, "sam", json!({}))
        .await;
    assert_eq!(assert_ok(&answer)["organisation"]["name"], "sam");

    // Only to your own, and not to one that blocked you.
    let body = json!({ "organisation": "elsewhere" });
    let answer = sam
        .send(&hub, "PUT", "/v1/session/organisation", body)
        .await;
    assert_code(&answer, "not_found");
    noor.ok(&hub, "PUT", "/v1/people/sam-too/block", Value::Null)
        .await;
    let body = json!({ "organisation": "noor" });
    let answer = sam
        .send(&hub, "PUT", "/v1/session/organisation", body)
        .await;
    assert_code(&answer, "not_found");
}

#[sqlx::test(migrations = false)]
async fn nobody_gets_a_second_account_in_a_organisation(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let noor = Browser::default();
    noor.sign_up_as(&hub, 1, "noor", json!({})).await;
    let eva = noor.invite(&hub, "eva", "member").await;
    let secret = noor.invitation(&hub, "other", "admin").await;

    // Eva keeps the account she has, and the invitation stays.
    let answer = eva.join(&hub, &secret, "eva").await;
    let body = assert_ok(&answer);
    assert_eq!(body["is_new"], false);
    assert_eq!(body["person"]["key"], "eva");
    assert_eq!(body["permissions"], json!(["products:use"]));

    // Blocked, she does not come back as somebody else.
    noor.ok(&hub, "PUT", "/v1/people/eva/block", Value::Null)
        .await;
    let answer = Browser::default().join(&hub, &secret, "eva").await;
    assert_code(&answer, "no_access");
    assert_eq!(count(&hub).await, "1 3 2 2");
}

#[sqlx::test(migrations = false)]
async fn a_flow_works_once_and_only_in_its_browser(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let noor = Browser::default();
    let start = noor.ok(&hub, "POST", "/v1/login/start", json!({})).await;
    let back = hub.github.approve(&start, 1, "noor");
    let mut wrong = back.clone();
    wrong["state"] = json!("another");
    assert_code(&finish(&noor, &hub, wrong).await, "invalid_request");
    let answer = finish(&Browser::default(), &hub, back.clone()).await;
    assert_code(&answer, "invalid_request");
    assert_ok(&finish(&noor, &hub, back.clone()).await);
    assert_code(&finish(&noor, &hub, back).await, "invalid_request");

    // Too late.
    let start = noor.ok(&hub, "POST", "/v1/login/start", json!({})).await;
    let back = hub.github.approve(&start, 1, "noor");
    hub.sql("UPDATE sign_in_flows SET expires_at = now()").await;
    assert_code(&finish(&noor, &hub, back).await, "invalid_request");

    for page in ["//evil.example", "https://evil.example"] {
        let body = json!({ "return_to": page });
        let answer = noor.send(&hub, "POST", "/v1/login/start", body).await;
        assert_code(&answer, "invalid_request");
    }
}

#[sqlx::test(migrations = false)]
async fn github_that_refuses_or_is_down_makes_nothing(pool: PgPool) {
    let hub = Server::open_hub(&pool).await;
    let noor = Browser::default();
    let start = noor.ok(&hub, "POST", "/v1/login/start", json!({})).await;
    let mut back = hub.github.approve(&start, 1, "noor");
    back["code"] = json!("made-up");
    let refused = finish(&noor, &hub, back).await;
    assert_code(&refused, "provider_refused");

    hub.github.set_down(true);
    let down = noor.sign_up_as(&hub, 1, "noor", json!({})).await;
    assert_eq!(down.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_code(&down, "provider_unavailable");
    for answer in [refused, down] {
        assert!(!answer.text.contains(CLIENT_SECRET), "{}", answer.text);
        assert!(!answer.text.contains(TOKEN), "{}", answer.text);
    }
    assert_eq!(count(&hub).await, "0 0 0 0");
}

/// The tables as they were with passwords, and what is left of them after the upgrade.
#[sqlx::test(migrations = false)]
async fn the_upgrade_from_passwords_keeps_the_accounts(pool: PgPool) {
    let until = |mut migrator: Migrator, version: i64| {
        migrator.migrations = migrator
            .migrations
            .iter()
            .filter(|migration| migration.version <= version)
            .cloned()
            .collect();
        migrator.set_ignore_missing(true);
        migrator
    };
    let core = sqlx::migrate!("../../crates/polder-core/migrations");
    until(core, 5).run(&pool).await.unwrap();
    let hub = (polder_hub::PRODUCT.migrations)();
    until(hub, 5002).run(&pool).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_1', 'acme');
         INSERT INTO people (id, workspace_id, key, name)
         VALUES ('per_1', 'wsp_1', 'noor', 'Noor'), ('per_2', 'wsp_1', 'eva', 'Eva'),
             ('per_3', 'wsp_1', 'tom', 'Tom'), ('per_4', 'wsp_1', 'kim', 'Kim');
         INSERT INTO local_accounts (person_id, password_hash)
         VALUES ('per_1', 'hash'), ('per_2', NULL);
         INSERT INTO github_accounts (github_id, person_id, login) VALUES (2, 'per_2', 'eva');
         INSERT INTO sign_in_links (person_id, hash, is_reset, made_by, expires_at)
         VALUES ('per_1', 'a', true, 'per_2', now() + interval '1 day'),
             ('per_3', 'b', false, 'per_2', now() + interval '1 day');",
    )
    .execute(&pool)
    .await
    .unwrap();

    polder_core::database::migrate(&pool, (polder_hub::PRODUCT.migrations)())
        .await
        .unwrap();
    let kept: String = sqlx::query_scalar(
        "SELECT concat_ws(' ', (SELECT count(*) FROM local_accounts),
            (SELECT count(*) FROM linked_accounts),
            (SELECT string_agg(person_id, ',') FROM sign_in_links),
            (SELECT count(*) FROM information_schema.columns
             WHERE table_schema = 'public' AND column_name IN ('password_hash', 'is_reset')))",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    // Both accounts and the invitation stay, and the link for a new password is gone.
    assert_eq!(kept, "2 1 per_3 0");
}
