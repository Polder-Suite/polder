//! Taking away access. Giving it needs Hub, so that is tested there.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/site.rs"]
mod site;

use axum::http::StatusCode;
use common::PRODUCT;
use polder_core::auth::ActorKind;
use serde_json::{Value, json};
use site::{Site, assert_code};
use sqlx::PgPool;

#[sqlx::test(migrations = false)]
async fn managing_accounts_needs_its_own_permission_and_a_person(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let tom = site.join("tom", &["people:read", "people:write"]).await;
    let all = PRODUCT.permissions;
    let path = "/v1/people/tom/sign-in";
    assert_code(
        &site.remove(&tom, "tom").await,
        StatusCode::FORBIDDEN,
        "missing_permission",
    );
    for (kind, key, permissions, code) in [
        (ActorKind::Agent, Some("noor"), all, "agent_not_allowed"),
        (ActorKind::Service, None, all, "person_required"),
        (
            ActorKind::Person,
            Some("noor"),
            &["people:write"],
            "missing_permission",
        ),
        // This token can do more than Tom's account.
        (ActorKind::Person, Some("tom"), all, "missing_permission"),
        // Eva has a token but no account.
        (ActorKind::Person, Some("eva"), all, "account_required"),
    ] {
        let token = site.token(kind, key, permissions).await;
        let answer = site.with_token(&token, "DELETE", path, Value::Null).await;
        assert_code(&answer, StatusCode::FORBIDDEN, code);
    }
    assert_eq!(site.session(&tom).await, StatusCode::OK);
    for key in ["ghost", "eva"] {
        let answer = site.remove(&noor, key).await;
        assert_code(&answer, StatusCode::NOT_FOUND, "not_found");
    }
}

#[sqlx::test(migrations = false)]
async fn nobody_removes_someone_with_more_permissions(pool: PgPool) {
    let (site, _) = Site::with_people(pool).await;
    // A list with every name is still less than all, which includes later ones.
    let eva = site.join("eva", PRODUCT.permissions).await;
    let answer = site.remove(&eva, "noor").await;
    assert_code(&answer, StatusCode::FORBIDDEN, "more_than_you_have");
    site.join("tom", &["people:read"]).await;
    let answer = site.remove(&eva, "tom").await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrations = false)]
async fn another_workspace_is_out_of_reach(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    site.sql(
        "INSERT INTO workspaces (id, name) VALUES ('wsp_2', 'other');
         INSERT INTO people (id, workspace_id, key, name) VALUES
            ('per_2', 'wsp_2', 'ada', 'Ada'), ('per_3', 'wsp_2', 'eva', 'Other Eva');
         INSERT INTO local_accounts (person_id, password_hash) VALUES ('per_2', 'x'), ('per_3', 'x');",
    )
    .await;
    let answer = site.remove(&noor, "ada").await;
    assert_code(&answer, StatusCode::NOT_FOUND, "not_found");

    // The same key in the other workspace keeps its session and its account.
    let other = site.sign_in("per_3").await;
    site.join("eva", &["people:read"]).await;
    let answer = site.remove(&noor, "eva").await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    assert_eq!(site.session(&other).await, StatusCode::OK);

    // An account elsewhere does not count as someone who stays here.
    let answer = site.remove(&noor, "noor").await;
    assert_code(&answer, StatusCode::CONFLICT, "last_account");
}

#[sqlx::test(migrations = false)]
async fn removing_ends_everything_but_keeps_the_person(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join("eva", &["all"]).await;
    let answer = site.remove(&noor, "eva").await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    assert_eq!(site.session(&eva).await, StatusCode::UNAUTHORIZED);
    let people = site.send("GET", "/v1/people", &noor, Value::Null).await;
    let eva = &people.body["items"][0];
    assert_eq!(eva["key"], "eva");
    assert_eq!(eva["sign_in"], "none");
    // Who she is in Hub stays known, so that she cannot come back as somebody new.
    assert_eq!(eva["linked"], true);
    let who: String =
        sqlx::query_scalar("SELECT person_key FROM audit_log WHERE action = 'account.removed'")
            .fetch_one(&site.pool)
            .await
            .unwrap();
    assert_eq!(who, "noor");
}

#[sqlx::test(migrations = false)]
async fn someone_with_all_permissions_always_stays(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let last = async |cookie: &str| {
        let answer = site.remove(cookie, "noor").await;
        assert_code(&answer, StatusCode::CONFLICT, "last_account");
    };
    last(&noor).await;
    // Someone who manages fewer permissions could never give them all back.
    site.join("tom", &["accounts:write"]).await;
    last(&noor).await;
    let eva = site.join("eva", &["all"]).await;
    // Someone who cannot sign in does not count.
    site.sql("DELETE FROM linked_people WHERE person_id = 'per_eva'")
        .await;
    last(&noor).await;
    site.sql("INSERT INTO linked_people (subject, person_id) VALUES ('per_eva', 'per_eva')")
        .await;

    // Both remove the other at the same time.
    let (a, b) = tokio::join!(site.remove(&noor, "eva"), site.remove(&eva, "noor"));
    let removed = [a.status, b.status]
        .iter()
        .filter(|status| **status == StatusCode::NO_CONTENT)
        .count();
    assert_eq!(removed, 1, "{} {}", a.body, b.body);
}

#[sqlx::test(migrations = false)]
async fn a_session_follows_the_account(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let eva = site.join("eva", &["people:read"]).await;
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
