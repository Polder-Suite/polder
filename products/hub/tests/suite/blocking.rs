//! Blocking and unblocking people in Hub, and ending their access in connected products.

use axum::http::StatusCode;
use polder_core::{config::SuiteSecret, hub};
use polder_testing::{Answer, send};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, SECRET, Server, assert_code},
};

async fn world(pool: &PgPool) -> (Server, Server, Browser, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", &["products:use"]).await;
    eva.sign_in(&work, &hub).await;
    (hub, work, noor, eva)
}

fn secret() -> SuiteSecret {
    SuiteSecret::new(SECRET).unwrap()
}

async fn make_token(
    browser: &Browser,
    server: &Server,
    kind: &str,
    name: &str,
    permission: &str,
) -> String {
    let body = json!({ "kind": kind, "name": name, "permissions": [permission] });
    let answer = browser.ok(server, "PUT", "/v1/tokens", body).await;
    answer["secret"].as_str().unwrap().to_owned()
}

async fn token_status(server: &Server, path: &str, token: &str) -> StatusCode {
    let auth = format!("Bearer {token}");
    let answer: Answer = send(
        &server.router,
        "GET",
        path,
        &[("authorization", &auth)],
        Value::Null,
    )
    .await;
    answer.status
}

#[sqlx::test(migrations = false)]
async fn blocking_ends_hub_and_product_access_but_keeps_service_tokens(pool: PgPool) {
    let (hub, work, noor, eva) = world(&pool).await;
    let eva_hub_token = make_token(&eva, &hub, "person", "Eva Hub", "products:use").await;
    let eva_work_token = make_token(&eva, &work, "person", "Eva Work", "people:read").await;
    let eva_agent_token = make_token(&eva, &work, "agent", "Eva Agent", "people:read").await;
    let service_token = make_token(&noor, &work, "service", "CI", "people:read").await;

    // An open invitation, which blocking must delete.
    let invitation = noor.invitation(&hub, "tom", &["products:use"]).await;

    // Only an administrator in a browser can block someone, and never themselves.
    assert_code(
        &eva.send(&hub, "PUT", "/v1/people/noor/block", Value::Null)
            .await,
        "missing_permission",
    );
    assert_code(
        &noor
            .send(&hub, "PUT", "/v1/people/noor/block", Value::Null)
            .await,
        "cannot_block_self",
    );
    let noor_hub_token = make_token(&noor, &hub, "person", "Noor Hub", "people:read").await;
    let auth = format!("Bearer {noor_hub_token}");
    let by_token = send(
        &hub.router,
        "PUT",
        "/v1/people/eva/block",
        &[("authorization", &auth)],
        Value::Null,
    )
    .await;
    assert_code(&by_token, "session_required");

    // Block Tom, who has not accepted yet. Then the invitation is dead, and there is no
    // new one.
    noor.ok(&hub, "PUT", "/v1/people/tom/block", Value::Null)
        .await;
    let answer = Browser::default().join(&hub, &invitation, "tom").await;
    assert_code(&answer, "not_found");
    let body = json!({ "permissions": ["people:read"] });
    assert_code(
        &noor
            .send(&hub, "PUT", "/v1/people/tom/sign-in-link", body)
            .await,
        "person_blocked",
    );
    noor.ok(&hub, "DELETE", "/v1/people/tom/block", Value::Null)
        .await;

    // Block Eva in Hub.
    let answer = noor
        .send(&hub, "PUT", "/v1/people/eva/block", Value::Null)
        .await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);

    // Hub rejects Eva's session, personal token and signing in again.
    assert!(!eva.is_in(&hub).await);
    assert_eq!(
        token_status(&hub, "/v1/products", &eva_hub_token).await,
        StatusCode::UNAUTHORIZED
    );
    assert_code(&eva.sign_up(&hub, "eva").await, "no_access");

    // Listed as blocked in Hub.
    let blocked = noor.get(&hub, "/v1/people/blocked").await;
    assert_eq!(blocked["items"][0]["key"], "eva");

    // Product worker checks Hub and revokes Eva's session, personal and agent tokens.
    assert!(eva.is_in(&work).await);
    let newly_blocked = hub::check_blocked(&work.pool, &hub.address(), &secret())
        .await
        .unwrap();
    assert_eq!(newly_blocked, 1);
    assert!(!eva.is_in(&work).await);
    assert_eq!(
        token_status(&work, "/v1/people", &eva_work_token).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        token_status(&work, "/v1/people", &eva_agent_token).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        token_status(&work, "/v1/people", &service_token).await,
        StatusCode::OK
    );

    // Calling again is a no-op.
    assert_eq!(
        hub::check_blocked(&work.pool, &hub.address(), &secret())
            .await
            .unwrap(),
        0
    );

    // Unblock Eva in Hub; old tokens stay revoked, and she can sign in again.
    let answer = noor
        .send(&hub, "DELETE", "/v1/people/eva/block", Value::Null)
        .await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    assert_eq!(
        noor.get(&hub, "/v1/people/blocked").await["items"],
        json!([])
    );
    assert_eq!(
        hub::check_blocked(&work.pool, &hub.address(), &secret())
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        token_status(&work, "/v1/people", &eva_work_token).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(eva.sign_up(&hub, "eva").await.status, StatusCode::OK);
    assert_eq!(eva.sign_in(&work, &hub).await.body["result"], "signed_in");
    assert!(eva.is_in(&work).await);
}

#[sqlx::test(migrations = false)]
async fn an_unreachable_or_empty_hub_locks_nobody_out(pool: PgPool) {
    let (_hub, work, _, eva) = world(&pool).await;
    let eva_work_token = make_token(&eva, &work, "person", "Eva Work", "people:read").await;

    // Unreachable Hub leaves sessions and tokens untouched.
    assert!(
        hub::check_blocked(&work.pool, "http://127.0.0.1:9", &secret())
            .await
            .is_err()
    );
    assert!(eva.is_in(&work).await);
    assert_eq!(
        token_status(&work, "/v1/people", &eva_work_token).await,
        StatusCode::OK
    );

    // Even if Hub returned no people (e.g. broken database), nobody gets locked out.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stub_url = format!("http://{}", listener.local_addr().unwrap());
    let stub = axum::Router::new().route(
        "/v1/suite/people",
        axum::routing::get(|| async { axum::Json(json!({ "people": [] })) }),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, stub).await.unwrap();
    });
    assert_eq!(
        hub::check_blocked(&work.pool, &stub_url, &secret())
            .await
            .unwrap(),
        0
    );
    task.abort();
    assert!(eva.is_in(&work).await);
    assert_eq!(
        token_status(&work, "/v1/people", &eva_work_token).await,
        StatusCode::OK
    );
}

#[sqlx::test(migrations = false)]
async fn blocking_someone_ends_the_links_that_they_made(pool: PgPool) {
    let hub = Server::hub(&pool).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    let eva = noor
        .invite(&hub, "eva", &["accounts:write", "people:write"])
        .await;
    // Eva keeps this one, to come back with a second account at GitHub.
    let secret = eva.invitation(&hub, "eve", &["accounts:write"]).await;
    let other = noor.invitation(&hub, "tom", &["people:write"]).await;
    noor.ok(&hub, "PUT", "/v1/people/eva/block", Value::Null)
        .await;
    let answer = Browser::default().join(&hub, &secret, "second").await;
    assert_code(&answer, "not_found");
    let answer = Browser::default().join(&hub, &other, "tom").await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
}
