//! Blocking and unblocking people in Hub, and ending their access in connected products.

use axum::http::StatusCode;
use polder_core::hub;
use polder_testing::{Answer, send};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, PASSWORD, Server, assert_code},
};

async fn world(pool: &PgPool) -> (Server, Server, Browser, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.connect(&work, &hub).await;
    let eva = noor.invite(&hub, "eva", &["products:use"]).await;
    noor.give(&work, "eva", json!({ "permissions": ["people:read"] }))
        .await;
    eva.sign_in(&work, &hub).await;
    (hub, work, noor, eva)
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

    // Make a password reset link before blocking; blocking must delete it.
    let reset_link = noor
        .ok(&hub, "PUT", "/v1/people/eva/sign-in-link", json!({}))
        .await;
    let reset_secret = reset_link["secret"].as_str().unwrap().to_owned();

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

    // Block Eva in Hub.
    let answer = noor
        .send(&hub, "PUT", "/v1/people/eva/block", Value::Null)
        .await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);

    // Hub rejects Eva's session, personal token, password login and old reset link.
    assert!(!eva.is_in(&hub).await);
    assert_eq!(
        token_status(&hub, "/v1/products", &eva_hub_token).await,
        StatusCode::UNAUTHORIZED
    );
    let login = json!({ "key": "eva", "password": PASSWORD });
    assert_code(
        &eva.send(&hub, "POST", "/v1/session", login).await,
        "wrong_login",
    );
    let use_reset = json!({ "secret": reset_secret, "password": "another long password" });
    assert_code(
        &eva.send(&hub, "POST", "/v1/sign-in-links/use", use_reset)
            .await,
        "not_found",
    );
    assert_code(
        &noor
            .send(&hub, "PUT", "/v1/people/eva/sign-in-link", json!({}))
            .await,
        "person_blocked",
    );

    // Listed as blocked in Hub.
    let blocked = noor.get(&hub, "/v1/people/blocked").await;
    assert_eq!(blocked["items"][0]["key"], "eva");

    // Product worker checks Hub and revokes Eva's session, personal and agent tokens.
    assert!(eva.is_in(&work).await);
    let newly_blocked = hub::check_blocked(&work.pool, &hub.address())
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
        hub::check_blocked(&work.pool, &hub.address())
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
        hub::check_blocked(&work.pool, &hub.address())
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        token_status(&work, "/v1/people", &eva_work_token).await,
        StatusCode::UNAUTHORIZED
    );
    let login = json!({ "key": "eva", "password": PASSWORD });
    assert_eq!(
        eva.send(&hub, "POST", "/v1/session", login).await.status,
        StatusCode::OK
    );
    assert_eq!(eva.sign_in(&work, &hub).await.body["result"], "signed_in");
    assert!(eva.is_in(&work).await);
}

#[sqlx::test(migrations = false)]
async fn an_unreachable_or_empty_hub_locks_nobody_out(pool: PgPool) {
    let (hub, work, _, eva) = world(&pool).await;
    let eva_work_token = make_token(&eva, &work, "person", "Eva Work", "people:read").await;

    // Unreachable Hub leaves sessions and tokens untouched.
    assert!(
        hub::check_blocked(&work.pool, "http://127.0.0.1:9")
            .await
            .is_err()
    );
    assert!(eva.is_in(&work).await);
    assert_eq!(
        token_status(&work, "/v1/people", &eva_work_token).await,
        StatusCode::OK
    );

    // Even if Hub returned no people (e.g. broken database), nobody gets locked out.
    let hub_id = work.text("SELECT hub_id FROM hub_connection").await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stub_url = format!("http://{}", listener.local_addr().unwrap());
    let (id_for_disc, id_for_people) = (hub_id.clone(), hub_id.clone());
    let stub = axum::Router::new()
        .route(
            "/.well-known/openid-configuration",
            axum::routing::get({
                let issuer = stub_url.clone();
                move || {
                    let (issuer, id) = (issuer.clone(), id_for_disc.clone());
                    async move {
                        axum::Json(json!({
                            "polder_hub_id": id,
                            "issuer": issuer,
                            "authorization_endpoint": format!("{issuer}/authorize"),
                            "token_endpoint": format!("{issuer}/v1/oauth/token"),
                            "jwks_uri": format!("{issuer}/v1/oauth/keys"),
                            "response_types_supported": ["code"],
                            "subject_types_supported": ["public"],
                            "id_token_signing_alg_values_supported": ["EdDSA"],
                        }))
                    }
                }
            }),
        )
        .route(
            "/v1/connect/people",
            axum::routing::get(move || {
                let id = id_for_people.clone();
                async move { axum::Json(json!({ "hub_id": id, "people": [] })) }
            }),
        )
        .route(
            "/v1/oauth/keys",
            axum::routing::get(|| async { axum::Json(json!({ "keys": [] })) }),
        );
    let task = tokio::spawn(async move {
        axum::serve(listener, stub).await.unwrap();
    });
    assert_eq!(hub::check_blocked(&work.pool, &stub_url).await.unwrap(), 0);
    task.abort();
    assert!(eva.is_in(&work).await);
    assert_eq!(
        token_status(&work, "/v1/people", &eva_work_token).await,
        StatusCode::OK
    );
    let _ = hub;
}
