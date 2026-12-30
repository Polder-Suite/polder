//! The Postgres connection pool.

use std::time::Duration;

use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};

/// Creates a pool that connects on first use, so a product can start and
/// report itself unhealthy while Postgres is down.
pub fn pool(options: PgConnectOptions) -> PgPool {
    PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(5))
        .connect_lazy_with(options)
}

/// Creates or updates the tables: first the shared ones, then the product's own.
pub async fn migrate(pool: &PgPool, mut product: Migrator) -> Result<(), MigrateError> {
    let mut core = sqlx::migrate!();
    // Both sets are recorded in one table, so each must accept the other's versions.
    core.set_ignore_missing(true).run(pool).await?;
    product.set_ignore_missing(true).run(pool).await
}

/// Whether Postgres answers a query within two seconds.
pub async fn is_reachable(pool: &PgPool) -> bool {
    let query = sqlx::query("SELECT 1").execute(pool);
    match tokio::time::timeout(Duration::from_secs(2), query).await {
        Ok(Ok(_)) => true,
        Ok(Err(error)) => {
            tracing::warn!(%error, "Postgres check failed");
            false
        }
        Err(_) => {
            tracing::warn!("Postgres check timed out");
            false
        }
    }
}
