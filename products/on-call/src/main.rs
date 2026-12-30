use polder_core::{config::Config, database, logging};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    logging::init();
    let config = Config::from_env()?;
    let app = polder_on_call::router(database::pool(config.database));
    let listener = tokio::net::TcpListener::bind(config.listen_addr).await?;
    tracing::info!(
        "Polder On-call listens on http://{}",
        listener.local_addr()?
    );
    axum::serve(listener, app).await?;
    Ok(())
}
