//! The theme is part of the profile in Hub, and the same in every product.

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{
    product::WORK,
    world::{Browser, Server},
};

async fn world(pool: &PgPool) -> (Server, Server, Browser) {
    let hub = Server::hub(pool).await;
    let work = Server::product(pool, &WORK, 4001, &hub).await;
    let noor = Browser::default();
    noor.set_up(&hub, "noor").await;
    noor.sign_in(&work, &hub).await;
    (hub, work, noor)
}

async fn theme(browser: &Browser, server: &Server) -> Value {
    browser.get(server, "/v1/session").await["theme"].clone()
}

async fn choose(browser: &Browser, server: &Server, theme: &str) {
    let body = json!({ "theme": theme });
    browser.ok(server, "PUT", "/v1/session/theme", body).await;
}

#[sqlx::test(migrations = false)]
async fn a_theme_chosen_anywhere_is_in_the_profile(pool: PgPool) {
    let (hub, work, noor) = world(&pool).await;
    assert_eq!(theme(&noor, &hub).await, Value::Null);
    assert_eq!(theme(&noor, &work).await, Value::Null);

    choose(&noor, &work, "dark").await;
    assert_eq!(theme(&noor, &work).await, "dark");
    assert_eq!(theme(&noor, &hub).await, "dark");

    choose(&noor, &hub, "light").await;
    let refreshed = noor.ok(&work, "POST", "/v1/hub/refresh", json!({})).await;
    assert_eq!(refreshed, json!({ "refreshed": true, "theme": "light" }));
    assert_eq!(theme(&noor, &work).await, "light");
}

#[sqlx::test(migrations = false)]
async fn a_product_keeps_nothing_that_hub_did_not_get(pool: PgPool) {
    let (mut hub, work, noor) = world(&pool).await;
    choose(&noor, &work, "dark").await;
    let refused = hub
        .call(
            "PUT",
            "/v1/suite/people/prs_x/theme",
            "wrong",
            json!({ "theme": "light" }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);

    hub.stop().await;
    let body = json!({ "theme": "light" });
    let failed = noor.send(&work, "PUT", "/v1/session/theme", body).await;
    assert_eq!(failed.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(failed.body["code"], "hub_unavailable");
    assert_eq!(theme(&noor, &work).await, "dark");
}
