//! An installation of Hub from before organisations keeps its data.

use axum::http::StatusCode;
use polder_hub::PRODUCT;
use polder_testing::{Api, OLD_SESSION, assert_organisation_kept, before_organisations, send};
use serde_json::Value;
use sqlx::PgPool;

#[sqlx::test(migrations = false)]
async fn what_was_there_before_organisations_stays_and_works(pool: PgPool) {
    before_organisations(
        &pool,
        &PRODUCT,
        5003,
        "INSERT INTO github_accounts (github_id, person_id, login)
             VALUES (7, 'per_old', 'noor-dev');",
    )
    .await;

    let api = Api::new(&PRODUCT, pool).await;
    assert_organisation_kept(&PRODUCT, &api).await;
    let cookie = format!("{}={OLD_SESSION}", PRODUCT.command);
    let headers = [("cookie", cookie.as_str())];
    let path = "/v1/session/organisations";
    let answer = send(&api.router, "GET", path, &headers, Value::Null).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["items"][0]["name"], "old");
    assert_eq!(answer.body["items"][0]["current"], true);
}
