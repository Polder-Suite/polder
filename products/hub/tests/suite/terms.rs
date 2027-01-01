//! Accepting the terms of an installation that has them.

use axum::http::StatusCode;
use polder_core::server::Product;
use polder_hub::Terms;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    fake_github::id_of,
    world::{Browser, Server, assert_code},
};

/// Hub of an installation that has terms.
const WITH_TERMS: Product = Product {
    router: |pool, sign_in| {
        let terms = Terms {
            terms_url: "https://polder.example/terms".to_owned(),
            privacy_url: "https://polder.example/privacy".to_owned(),
        };
        polder_hub::router_with(pool, sign_in, Some(terms))
    },
    ..polder_hub::PRODUCT
};

/// Noor set up Hub in "acme", which asks nothing about terms. Then it has terms, and
/// anybody can sign up.
async fn world(pool: &PgPool) -> (Server, Browser) {
    let mut hub = Server::hub(pool).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    hub.open_sign_up().await;
    hub.restart(&WITH_TERMS).await;
    (hub, noor)
}

async fn accepted(hub: &Server) -> String {
    let sql = "SELECT coalesce(string_agg(p.key || ' ' || t.terms_url, ','), '')
        FROM terms_acceptances t JOIN people p ON p.id = t.person_id";
    hub.text(sql).await
}

#[sqlx::test(migrations = false)]
async fn an_organisation_needs_the_terms_accepted(pool: PgPool) {
    let (hub, _noor) = world(&pool).await;
    let eva = Browser::default();
    let answer = eva.github(&hub, id_of("eva"), "eva", json!({})).await;
    let needed = answer.body["organisation_needed"].clone();
    assert_eq!(
        needed["terms"]["privacy_url"],
        "https://polder.example/privacy"
    );

    for body in [
        json!({ "state": needed["state"], "organisation": "Globex" }),
        json!({ "state": needed["state"], "organisation": "Globex", "accept_terms": false }),
    ] {
        let answer = eva
            .send(&hub, "POST", "/v1/github/organisation", body)
            .await;
        assert_code(&answer, "terms_not_accepted");
        assert!(!eva.is_in(&hub).await);
    }
    assert_eq!(accepted(&hub).await, "");

    let body = json!({ "state": needed["state"], "organisation": "Globex", "accept_terms": true });
    eva.ok(&hub, "POST", "/v1/github/organisation", body).await;
    assert_eq!(accepted(&hub).await, "eva https://polder.example/terms");

    // Deleting the account removes the record, with the organisation.
    let body = json!({ "delete_organisations": ["Globex"] });
    eva.ok(&hub, "POST", "/v1/account/delete", body).await;
    assert_eq!(accepted(&hub).await, "");
}

#[sqlx::test(migrations = false)]
async fn an_invitation_needs_the_terms_accepted(pool: PgPool) {
    let (hub, noor) = world(&pool).await;
    let secret = noor.invitation(&hub, "eva", "member").await;
    let eva = Browser::default();
    let body = json!({ "secret": secret });
    let link = eva
        .ok(&hub, "POST", "/v1/sign-in-links/look-up", body)
        .await;
    assert_eq!(link["terms"]["terms_url"], "https://polder.example/terms");

    let answer = eva.join(&hub, &secret, "eva").await;
    assert_code(&answer, "terms_not_accepted");
    assert_eq!(accepted(&hub).await, "");

    let start = json!({ "invitation": secret, "accept_terms": true });
    let answer = eva.github(&hub, id_of("eva"), "eva", start).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(accepted(&hub).await, "eva https://polder.example/terms");

    // Someone who stays in the organisation after that keeps no record either.
    eva.ok(
        &hub,
        "POST",
        "/v1/account/delete",
        json!({ "delete_organisations": [] }),
    )
    .await;
    assert_eq!(accepted(&hub).await, "");
}

#[sqlx::test(migrations = false)]
async fn without_terms_nobody_hears_of_them(pool: PgPool) {
    let mut hub = Server::hub(&pool).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    hub.open_sign_up().await;
    let secret = noor.invitation(&hub, "tom", "member").await;
    let body = json!({ "secret": secret });
    let link = noor
        .ok(&hub, "POST", "/v1/sign-in-links/look-up", body)
        .await;
    assert_eq!(link["terms"], Value::Null);
    let eva = Browser::default();
    let answer = eva.github(&hub, id_of("eva"), "eva", json!({})).await;
    let needed = &answer.body["organisation_needed"];
    assert_eq!(needed["terms"], Value::Null);
    eva.name_organisation(&hub, needed, "Globex").await;
    assert!(eva.is_in(&hub).await);
    assert_eq!(accepted(&hub).await, "");
}
