#[tokio::main]
async fn main() -> anyhow::Result<()> {
    polder_core::server::run(&polder_on_call::PRODUCT, |pool| async {
        tracing::warn!("Pages are only stored for now: nobody gets a message or a call yet");
        polder_on_call::worker::run(pool).await;
    })
    .await
}
