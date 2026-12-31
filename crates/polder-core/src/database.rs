//! The Postgres connection pool.

use std::time::Duration;

use anyhow::Context;
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, Error, Executor};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// The codes of Postgres for a database that is not there, and one that is.
const NO_SUCH_DATABASE: &str = "3D000";
const DATABASE_EXISTS: &str = "42P04";
/// What the slower one gets when two programs create the same database at once.
const UNIQUE_VIOLATION: &str = "23505";

/// Creates a pool that connects on first use, so a product can start and
/// report itself unhealthy while Postgres is down.
pub fn pool(options: PgConnectOptions) -> PgPool {
    PgPoolOptions::new()
        .acquire_timeout(CONNECT_TIMEOUT)
        .connect_lazy_with(options)
}

/// Creates the database when Postgres says that it does not exist. Any other
/// problem with the connection is left to whoever uses the database next.
pub async fn create_if_missing(options: &PgConnectOptions) -> anyhow::Result<()> {
    match tokio::time::timeout(CONNECT_TIMEOUT, options.connect()).await {
        Ok(Ok(connection)) => {
            // It works, so a failure to say goodbye does not matter.
            let _ = connection.close().await;
            return Ok(());
        }
        Ok(Err(error)) if has_code(&error, &[NO_SUCH_DATABASE]) => {}
        Ok(Err(_)) | Err(_) => return Ok(()),
    }
    // Postgres uses the name of the user when there is no database name.
    let name = options.get_database().unwrap_or(options.get_username());
    let failed = || {
        format!(
            "the database {name:?} does not exist and could not be created. \
             Create it yourself, or let the user in DATABASE_URL create databases"
        )
    };
    // This one is always there, and creating a database needs a connection to another one.
    let maintenance = options.clone().database("postgres");
    let mut connection = tokio::time::timeout(CONNECT_TIMEOUT, maintenance.connect())
        .await
        .with_context(failed)?
        .with_context(failed)?;
    // A name cannot be a parameter here, so it is quoted.
    let create = format!("CREATE DATABASE \"{}\"", name.replace('"', "\"\""));
    match connection.execute(AssertSqlSafe(create)).await {
        Ok(_) => tracing::info!("Created the database {name:?}, because it did not exist"),
        Err(error) if has_code(&error, &[DATABASE_EXISTS, UNIQUE_VIOLATION]) => {}
        Err(error) => return Err(error).with_context(failed),
    }
    let _ = connection.close().await;
    Ok(())
}

fn has_code(error: &Error, codes: &[&str]) -> bool {
    error
        .as_database_error()
        .and_then(|error| error.code())
        .is_some_and(|code| codes.contains(&code.as_ref()))
}

/// The name of the migration with which a product starts to use the word organisation.
/// What it has before that one was written for the tables that core had before 0007.
const ORGANISATIONS: &str = "organisations";

/// Creates or updates the tables: first the shared ones, then the product's own.
///
/// Core renamed tables that older product migrations name. On an empty database those
/// migrations run first, on the tables as they were then.
pub async fn migrate(pool: &PgPool, mut product: Migrator) -> Result<(), MigrateError> {
    // On a connection of its own that is closed afterwards. A migration that fails keeps
    // its lock, and another try on another connection would wait for it forever.
    let own = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(CONNECT_TIMEOUT)
        .connect_lazy_with((*pool.connect_options()).clone());
    let mut core = sqlx::migrate!();
    // Both sets are recorded in one table, so each must accept the other's versions.
    core.set_ignore_missing(true);
    product.set_ignore_missing(true);
    let result = run_in_order(&own, &core, &product).await;
    own.close().await;
    result
}

async fn run_in_order(
    pool: &PgPool,
    core: &Migrator,
    product: &Migrator,
) -> Result<(), MigrateError> {
    let renamed = product
        .iter()
        .find(|migration| migration.description == ORGANISATIONS);
    if let Some(renamed) = renamed {
        core.run_to(6, pool).await?;
        product.run_to(renamed.version - 1, pool).await?;
    }
    core.run(pool).await?;
    product.run(pool).await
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
