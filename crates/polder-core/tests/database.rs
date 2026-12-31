#![allow(clippy::unwrap_used)]

use polder_core::database::{create_if_missing, is_reachable, pool};
use sqlx::{AssertSqlSafe, PgPool, postgres::PgConnectOptions};

/// The options for a database that does not exist yet. The name needs quotes.
fn missing(pool: &PgPool, label: &str) -> (PgConnectOptions, String) {
    let name = format!("Polder \"{label}\" {}", std::process::id());
    let options = pool.connect_options().as_ref().clone().database(&name);
    (options, name.replace('"', "\"\""))
}

async fn exists(pool: &PgPool, options: &PgConnectOptions) -> bool {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1)")
        .bind(options.get_database())
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn drop_database(pool: &PgPool, quoted: &str) {
    sqlx::query(AssertSqlSafe(format!(
        "DROP DATABASE \"{quoted}\" WITH (FORCE)"
    )))
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrations = false)]
async fn creates_a_missing_database_and_keeps_an_existing_one(admin: PgPool) {
    let (options, quoted) = missing(&admin, "new");
    create_if_missing(&options).await.unwrap();

    let new = pool(options.clone());
    assert!(is_reachable(&new).await);
    sqlx::query("CREATE TABLE kept ()")
        .execute(&new)
        .await
        .unwrap();
    create_if_missing(&options).await.unwrap();
    sqlx::query("SELECT FROM kept").execute(&new).await.unwrap();

    new.close().await;
    drop_database(&admin, &quoted).await;
}

#[sqlx::test(migrations = false)]
async fn two_programs_can_start_at_the_same_time(admin: PgPool) {
    let (options, quoted) = missing(&admin, "twice");
    let (first, second) = tokio::join!(create_if_missing(&options), create_if_missing(&options));
    first.unwrap();
    second.unwrap();
    assert!(exists(&admin, &options).await);
    drop_database(&admin, &quoted).await;
}

#[sqlx::test(migrations = false)]
async fn says_what_to_do_when_it_may_not_create_the_database(admin: PgPool) {
    let (options, _) = missing(&admin, "refused");
    // Refuses the same statement as a user without the right to create databases.
    let options = options.options([("default_transaction_read_only", "on")]);
    let error = format!("{:#}", create_if_missing(&options).await.unwrap_err());
    assert!(error.contains("Create it yourself"), "{error}");
    assert!(!exists(&admin, &options).await);
}

#[tokio::test]
async fn leaves_an_unreachable_postgres_to_the_next_check() {
    // Nothing listens on port 1.
    let options = PgConnectOptions::new().host("127.0.0.1").port(1);
    create_if_missing(&options).await.unwrap();
}
