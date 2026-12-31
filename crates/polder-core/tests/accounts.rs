//! What an account may do. Giving and taking access is done in Hub, and tested there.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/site.rs"]
mod site;

use axum::http::StatusCode;
use common::PRODUCT;
use serde_json::{Value, json};
use site::Site;
use sqlx::PgPool;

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
