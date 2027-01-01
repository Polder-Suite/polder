//! `SUITE_SECRET`, and what a product does when Hub is not as it should be.

use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, SECRET, Server, assert_code},
};

const OTHER: &str = "another-secret-that-is-long-enough-too";

async fn world(pool: &PgPool) -> (Server, Server, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    (hub, work, noor)
}

#[sqlx::test(migrations = false)]
async fn a_product_learns_no_more_than_it_needs(pool: PgPool) {
    let (hub, _, noor) = world(&pool).await;
    let body = json!({ "name": "Tom", "email": "tom@acme.example" });
    noor.ok(&hub, "PUT", "/v1/people/tom", body).await;
    let answer = hub
        .call("GET", "/v1/suite/people", SECRET, Value::Null)
        .await;
    let person = answer.body["people"][0].as_object().unwrap();
    assert_eq!(
        person.keys().collect::<Vec<_>>(),
        [
            "blocked",
            "deleted",
            "key",
            "name",
            "organisation_id",
            "subject"
        ]
    );
    assert!(!answer.text.contains("acme.example"));
    // The secret opens nothing else.
    for path in ["/v1/people", "/v1/products", "/v1/session"] {
        let answer = hub.call("GET", path, SECRET, Value::Null).await;
        assert_code(&answer, "unauthorized");
    }
}

#[sqlx::test(migrations = false)]
async fn a_wrong_or_missing_secret_gets_no_people(pool: PgPool) {
    let (hub, _, _) = world(&pool).await;
    for secret in ["", OTHER, &SECRET[1..]] {
        let answer = hub
            .call("GET", "/v1/suite/people", secret, Value::Null)
            .await;
        assert_code(&answer, "wrong_secret");
        assert!(!answer.text.contains(SECRET));
    }
    for _ in 0..10 {
        hub.call("GET", "/v1/suite/people", OTHER, Value::Null)
            .await;
    }
    let answer = hub
        .call("GET", "/v1/suite/people", OTHER, Value::Null)
        .await;
    assert_code(&answer, "too_many_tries");
    // The right one always works.
    let answer = hub
        .call("GET", "/v1/suite/people", SECRET, Value::Null)
        .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
}

#[sqlx::test(migrations = false)]
async fn a_product_with_another_secret_is_refused(pool: PgPool) {
    let (hub, mut work, noor) = world(&pool).await;
    work.use_secret(&WORK, OTHER).await;
    let answer = noor.send(&work, "GET", "/v1/hub/people", Value::Null).await;
    assert_code(&answer, "hub_refused");
    let answer = noor.sign_in(&work, &hub).await;
    assert_code(&answer, "hub_refused");
    // Whoever is in stays in.
    assert!(noor.is_in(&work).await);
}

#[sqlx::test(migrations = false)]
async fn a_product_only_talks_to_an_address_that_is_a_hub(pool: PgPool) {
    let (hub, mut work, noor) = world(&pool).await;
    // Nothing there, a database, and a server that sends us on.
    let elsewhere = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let moved = format!("http://{}", elsewhere.local_addr().unwrap());
    let target = hub.address();
    let router = axum::Router::new().fallback(move |uri: axum::http::Uri| async move {
        axum::response::Redirect::temporary(&format!("{target}{uri}"))
    });
    tokio::spawn(async move { axum::serve(elsewhere, router).await });
    let postgres = std::env::var("DATABASE_URL").unwrap();
    let port = postgres.rsplit(':').next().unwrap();
    let port = port.split('/').next().unwrap();
    let mut answers = Vec::new();
    for address in [
        "http://127.0.0.1:1",
        &format!("http://127.0.0.1:{port}"),
        &moved,
    ] {
        work.use_hub_at(&WORK, address).await;
        let answer = noor.send(&work, "POST", "/v1/hub/sign-in", json!({})).await;
        assert_code(&answer, "hub_unavailable");
        answers.push(answer.text);
    }
    // One answer for all, so that it tells nothing about what is there.
    assert!(answers.iter().all(|answer| *answer == answers[0]));
    let flows = "SELECT count(*)::text FROM sign_in_flows";
    assert_eq!(work.text(flows).await, "0");
}
