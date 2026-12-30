//! The Postgres connection pool.

use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};

/// Creates a pool that connects on first use, so a product can start and
/// report itself unhealthy while Postgres is down.
pub fn pool(options: PgConnectOptions) -> PgPool {
    PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(5))
        .connect_lazy_with(options)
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
