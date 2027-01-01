#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/site.rs"]
mod site;

use axum::http::StatusCode;
use serde_json::json;
use site::{Site, assert_code};
use sqlx::PgPool;

#[sqlx::test(migrations = false)]
async fn a_person_is_saved_with_a_name_and_email_that_fit(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    let body = json!({ "name": "  Sam Smit ", "email": " sam@acme.example " });
    let answer = site.send("PUT", "/v1/people/sam", &noor, body).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["name"], "Sam Smit");
    assert_eq!(answer.body["email"], "sam@acme.example");
    let body = json!({ "name": "é".repeat(100), "email": "" });
    let answer = site.send("PUT", "/v1/people/sam", &noor, body).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(answer.body["email"], json!(null));
}

/// Hub sends every name to every product, so one that has no end would stop that for
/// everybody.
#[sqlx::test(migrations = false)]
async fn a_name_or_email_that_does_not_fit_changes_nothing(pool: PgPool) {
    let (site, noor) = Site::with_people(pool).await;
    for body in [
        json!({ "name": "x".repeat(101) }),
        json!({ "name": "  " }),
        json!({ "name": "Eva", "email": "eva" }),
        json!({ "name": "Eva", "email": format!("{}@acme.example", "e".repeat(254)) }),
    ] {
        let answer = site.send("PUT", "/v1/people/eva", &noor, body).await;
        assert_code(&answer, StatusCode::BAD_REQUEST, "invalid_request");
    }
    let (name, email): (String, Option<String>) =
        sqlx::query_as("SELECT name, email FROM people WHERE key = 'eva'")
            .fetch_one(&site.pool)
            .await
            .unwrap();
    assert_eq!((name.as_str(), email), ("eva", None));
    // The database refuses it too, for code that forgets to ask.
    for sql in [
        "UPDATE people SET name = repeat('x', 101)",
        "UPDATE people SET email = repeat('x', 255)",
    ] {
        assert!(sqlx::query(sql).execute(&site.pool).await.is_err());
    }
}

#[sqlx::test(migrations = false)]
async fn what_was_too_long_before_the_limits_is_made_to_fit(pool: PgPool) {
    let (site, _) = Site::with_people(pool).await;
    site.sql(
        "ALTER TABLE people DROP CONSTRAINT people_name_length,
            DROP CONSTRAINT people_email_length;
         ALTER TABLE organisations DROP CONSTRAINT organisations_name_length;
         ALTER TABLE workspaces DROP CONSTRAINT workspaces_name_length;
         INSERT INTO organisations (id, name) VALUES
            ('org_long_1', repeat('o', 300) || '1'), ('org_long_2', repeat('o', 300) || '2');
         UPDATE workspaces SET name = repeat('w', 300);
         UPDATE people SET name = repeat('é', 5000), email = repeat('x', 5000)
            WHERE key = 'eva';
         UPDATE people SET name = ' ' WHERE key = 'tom';",
    )
    .await;
    site.sql(include_str!("../migrations/0013_text_limits.sql"))
        .await;
    let people: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT name, email FROM people ORDER BY key")
            .fetch_all(&site.pool)
            .await
            .unwrap();
    let expected = ["é".repeat(100), "Noor de Vries".into(), "tom".into()];
    assert_eq!(people, expected.map(|name| (name, None)));
    let longest: (i32, i32) = sqlx::query_as(
        "SELECT (SELECT max(char_length(name)) FROM organisations),
            (SELECT max(char_length(name)) FROM workspaces)",
    )
    .fetch_one(&site.pool)
    .await
    .unwrap();
    assert_eq!(longest, (91, 100));
}
