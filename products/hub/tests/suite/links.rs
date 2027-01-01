//! Invitations.

use axum::http::StatusCode;
use polder_core::auth::ActorKind;
use polder_hub::PRODUCT;
use polder_testing::{Answer, send};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::site::{SAME_SITE, Site, assert_code, cookies};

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

    let body = json!({ "role": "member" });
    let made = site.make_link(&noor, "eva", body).await;
    assert_eq!(made.headers["cache-control"], "no-store");
    let secret = made.body["secret"].as_str().unwrap();
    let eva = site.sign_in_of(&noor, "eva").await;
    assert_eq!(eva["sign_in"], "invited");
    assert_eq!(eva["link_expires_at"], made.body["expires_at"]);

    let shown = site.look_up(secret).await;
    let expected = json!({
        "organisation": { "name": "acme" },
        "person": { "key": "eva", "name": "eva" },
        "expires_at": made.body["expires_at"],
        "terms": null,
    });
    assert_eq!(shown.body, expected);

    let answer = site.accept(secret, "eva").await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.body["person"]["key"], "eva");
    assert_eq!(answer.body["permissions"], json!(["products:use"]));
    let eva = cookies(&answer);
    assert_eq!(site.session(&eva).await, StatusCode::OK);
    assert_eq!(site.sign_in_of(&noor, "eva").await["sign_in"], "active");

    assert_code(
        &site.accept(secret, "tom").await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
    assert_not_valid(&site.look_up(secret).await);
    // Making the account does not end the session of who invited her.
    assert_eq!(site.session(&noor).await, StatusCode::OK);
}

#[sqlx::test(migrations = false)]
async fn every_link_that_does_not_work_gets_the_same_answer(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let all = json!({ "role": "admin" });

    let used = site.secret(&noor, "eva", all.clone()).await;
    site.accept(&used, "eva").await;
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

    let unknown = site.look_up("polder_00").await;
    assert_not_valid(&unknown);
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
    for secret in [&used, &replaced, &withdrawn, &expired] {
        let answer = site.look_up(secret).await;
        assert_eq!(answer.status, unknown.status);
        assert_eq!(answer.text, unknown.text);
        let answer = site.accept(secret, "kim").await;
        assert_code(&answer, StatusCode::NOT_FOUND, "not_found");
    }
    assert_eq!(site.sign_in_of(&noor, "tom").await["sign_in"], "none");
}

#[sqlx::test(migrations = false)]
async fn only_one_of_two_uses_at_once_wins(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let body = json!({ "role": "member" });
    let secret = site.secret(&noor, "eva", body).await;
    let (a, b) = tokio::join!(site.accept(&secret, "eva"), site.accept(&secret, "kim"));
    let mut statuses = [a.status, b.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::NOT_FOUND]);
    let linked: i64 = sqlx::query_scalar("SELECT count(*) FROM github_accounts")
        .fetch_one(&site.pool)
        .await
        .unwrap();
    assert_eq!(linked, 2);
}

#[sqlx::test(migrations = false)]
async fn an_account_that_exists_gets_no_link(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join(&noor, "eva", "member").await;
    // Also not for itself, and also not one that cannot sign in anymore.
    for (cookie, key) in [(&noor, "eva"), (&noor, "noor"), (&eva, "eva")] {
        let body = json!({ "role": "member" });
        let answer = site.make_link(cookie, key, body).await;
        let code = match cookie == &eva {
            true => "missing_permission",
            false => "has_account",
        };
        assert_eq!(answer.body["code"], code, "{}", answer.body);
    }
    // Without its GitHub account it gets one, which needs no permissions: it keeps its own.
    unlink(&site, "eva").await;
    let answer = site.make_link(&noor, "eva", json!({})).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
}

/// As after the update that removed passwords: an account with no GitHub account on it.
async fn unlink(site: &Site, key: &str) {
    sqlx::query(
        "DELETE FROM github_accounts g USING people p WHERE p.id = g.person_id AND p.key = $1",
    )
    .bind(key)
    .execute(&site.pool)
    .await
    .unwrap();
}

async fn count(site: &Site, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(&site.pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = false)]
async fn an_account_without_github_is_invited_and_keeps_its_permissions(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    site.join(&noor, "eva", "admin").await;
    let tom = site.join(&noor, "tom", "member").await;
    // An account from before roles, which manages accounts and has not everything.
    some_permissions(&site, "tom", "{accounts:write,products:use}").await;
    unlink(&site, "eva").await;
    let without = site
        .send("GET", "/v1/people/without-github", &noor, Value::Null)
        .await;
    assert_eq!(
        without.body["items"],
        json!([{ "key": "eva" }]),
        "{}",
        without.body
    );

    // Whoever uses the link becomes Eva, so the maker needs what Eva has, not only what
    // the link says.
    let body = json!({ "role": "member" });
    let refused = site.make_link(&tom, "eva", body.clone()).await;
    assert_code(&refused, StatusCode::FORBIDDEN, "more_than_you_have");

    let secret = site.secret(&noor, "eva", body).await;
    let refused = site
        .send("DELETE", "/v1/people/eva/sign-in-link", &tom, Value::Null)
        .await;
    assert_code(&refused, StatusCode::FORBIDDEN, "more_than_you_have");
    let accounts = count(&site, "local_accounts").await;
    let answer = site.accept(&secret, "eva").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["person"]["key"], "eva");
    assert_eq!(answer.body["permissions"], json!(PRODUCT.permissions));
    assert_eq!(count(&site, "local_accounts").await, accounts);
    assert_eq!(count(&site, "organisations").await, 1);
    // Signing in without the link finds the same account from now on.
    let again = site.github("eva", json!({})).await;
    assert_eq!(again.body["person"]["key"], "eva", "{}", again.body);
}

#[sqlx::test(migrations = false)]
async fn a_link_replaced_or_withdrawn_while_it_is_accepted_does_not_work(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    for (key, change) in [
        (
            "eva",
            "UPDATE sign_in_links SET hash = '\\x00', permissions = NULL",
        ),
        ("tom", "DELETE FROM sign_in_links"),
    ] {
        let body = json!({ "role": "member" });
        let secret = site.secret(&noor, key, body).await;
        // Someone else is changing the organisation, so accepting waits after it has
        // found the link.
        let mut other = site.pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM organisations FOR NO KEY UPDATE")
            .execute(&mut *other)
            .await
            .unwrap();
        let replace = async {
            let waiting = "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                WHERE datname = current_database() AND wait_event_type = 'Lock'
                  AND query LIKE '%FOR NO KEY UPDATE')";
            while !sqlx::query_scalar::<_, bool>(waiting)
                .fetch_one(&site.pool)
                .await
                .unwrap()
            {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            sqlx::raw_sql(change).execute(&mut *other).await.unwrap();
            other.commit().await.unwrap();
        };
        let (answer, ()) = tokio::join!(site.accept(&secret, key), replace);
        assert_code(&answer, StatusCode::NOT_FOUND, "not_found");
    }
    assert_eq!(count(&site, "local_accounts").await, 1);
}

#[sqlx::test(migrations = false)]
async fn managing_accounts_needs_its_own_permission_and_a_person(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let tom = site.join(&noor, "tom", "member").await;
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

    let body = json!({ "role": "member" });
    for (method, path, body) in [
        ("PUT", "/v1/people/eva/sign-in-link", body),
        ("DELETE", "/v1/people/eva/sign-in-link", Value::Null),
    ] {
        let answer = site.send(method, path, &tom, body.clone()).await;
        assert_code(&answer, StatusCode::FORBIDDEN, "missing_permission");
        for (token, code) in [
            (&agent, "agent_not_allowed"),
            (&service, "person_required"),
            (&weak, "missing_permission"),
            (&strong, "missing_permission"),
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
    let eva = site.join(&noor, "eva", "member").await;
    // An account from before roles, which manages accounts and has not everything.
    some_permissions(&site, "eva", "{accounts:write,products:use}").await;
    let refused = |answer: &Answer| {
        assert_code(answer, StatusCode::FORBIDDEN, "more_than_you_have");
    };
    let admin = json!({ "role": "admin" });
    let member = json!({ "role": "member" });
    refused(&site.make_link(&eva, "tom", admin.clone()).await);

    // An open invitation with more permissions is not hers to change either.
    let secret = site.secret(&noor, "tom", admin).await;
    refused(&site.make_link(&eva, "tom", member).await);
    let path = "/v1/people/tom/sign-in-link";
    refused(&site.send("DELETE", path, &eva, Value::Null).await);
    assert_eq!(site.look_up(&secret).await.status, StatusCode::OK);
    site.send("DELETE", path, &noor, Value::Null).await;

    // What she has herself, she can give.
    let tom = site.join(&eva, "tom", "member").await;
    assert_eq!(site.session(&tom).await, StatusCode::OK);
}

/// Sets what an account may do, as was possible before there were roles.
async fn some_permissions(site: &Site, key: &str, permissions: &str) {
    sqlx::query(
        "UPDATE local_accounts a SET permissions = $2::text[] FROM people p
         WHERE p.id = a.person_id AND p.key = $1",
    )
    .bind(key)
    .bind(permissions)
    .execute(&site.pool)
    .await
    .unwrap();
}

#[sqlx::test(migrations = false)]
async fn a_link_says_what_is_wrong_with_it(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    for body in [
        json!({ "role": "owner" }),
        json!({ "permissions": ["all"] }),
    ] {
        let answer = site.make_link(&noor, "eva", body).await;
        assert_code(&answer, StatusCode::UNPROCESSABLE_ENTITY, "invalid_body");
    }
    let body = json!({ "workspaces": ["nope"] });
    let answer = site.make_link(&noor, "eva", body).await;
    assert_code(&answer, StatusCode::BAD_REQUEST, "unknown_workspace");
    let body = json!({ "role": "admin" });
    let answer = site.make_link(&noor, "ghost", body).await;
    assert_code(&answer, StatusCode::NOT_FOUND, "not_found");
}

#[sqlx::test(migrations = false)]
async fn a_stranger_cannot_block_a_link_or_look_at_one_from_another_site(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let secret = site.secret(&noor, "eva", json!({ "role": "member" })).await;
    for (path, body) in [
        ("/v1/sign-in-links/look-up", json!({ "secret": secret })),
        ("/v1/github/start", json!({ "invitation": secret })),
    ] {
        for headers in [vec![], vec![("sec-fetch-site", "cross-site")]] {
            let answer = send(&site.router, "POST", path, &headers, body.clone()).await;
            assert_code(&answer, StatusCode::FORBIDDEN, "cross_site");
        }
    }
    for _ in 0..10 {
        assert_not_valid(&site.look_up("polder_guess").await);
    }
    let answer = site.look_up("polder_guess").await;
    assert_code(&answer, StatusCode::TOO_MANY_REQUESTS, "too_many_tries");
    assert_eq!(site.look_up(&secret).await.status, StatusCode::OK);
    let answer = site.accept(&secret, "eva").await;
    assert_eq!(answer.status, StatusCode::OK);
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
    let invite = json!({ "role": "member" });
    let first = send_with_key("PUT", path, &noor, invite.clone()).await;
    // The same key makes a new link, because the first is stored nowhere.
    let second = send_with_key("PUT", path, &noor, invite.clone()).await;
    let secrets = [&first, &second].map(|a| a.body["secret"].as_str().unwrap().to_owned());
    assert_ne!(secrets[0], secrets[1]);
    send_with_key("DELETE", path, &noor, Value::Null).await;
    let third = send_with_key("PUT", path, &noor, invite).await;
    let third = third.body["secret"].as_str().unwrap();
    let look_up = json!({ "secret": third });
    send_with_key("POST", "/v1/sign-in-links/look-up", "", look_up).await;
    assert_eq!(site.accept(third, "eva").await.status, StatusCode::OK);
    // One more, so that there is a link in the table.
    let open = site.secret(&noor, "tom", json!({ "role": "admin" })).await;

    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM idempotency_keys")
        .fetch_one(&site.pool)
        .await
        .unwrap();
    assert_eq!(stored, 0);
    let everything: String = sqlx::query_scalar(
        "SELECT concat((SELECT string_agg(l::text, ' ') FROM sign_in_links l),
            (SELECT string_agg(a::text, ' ') FROM local_accounts a),
            (SELECT string_agg(f::text, ' ') FROM sign_in_flows f),
            (SELECT string_agg(t::text, ' ') FROM tokens t),
            (SELECT string_agg(l::text, ' ') FROM audit_log l))",
    )
    .fetch_one(&site.pool)
    .await
    .unwrap();
    assert!(everything.contains("invitation.made"));
    for secret in [&secrets[0], &secrets[1], third, &open] {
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
        ("noor", "link.withdrawn", "eva"),
        ("noor", "invitation.made", "eva"),
        ("eva", "account.made", "eva"),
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
    assert_eq!(details["permissions"], json!(["products:use"]));
    assert_eq!(details["workspaces"], json!(["general"]));
}

/// Hub makes no such link, so this is one that was there when the account got GitHub.
#[sqlx::test(migrations = false)]
async fn a_link_for_someone_with_github_links_nothing(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    site.join(&noor, "eva", "member").await;
    sqlx::query(
        "INSERT INTO sign_in_links (person_id, hash, permissions, made_by, expires_at)
         SELECT p.id, $1, '{}', p.id, now() + interval '1 day' FROM people p WHERE p.key = 'eva'",
    )
    .bind(polder_core::auth::hash("a-secret"))
    .execute(&site.pool)
    .await
    .unwrap();
    let answer = site.accept("a-secret", "kim").await;
    assert_code(&answer, StatusCode::NOT_FOUND, "not_found");
}
