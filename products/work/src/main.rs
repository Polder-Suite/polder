#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Work has no background work yet.
    polder_core::server::run(&polder_work::PRODUCT, |_| std::future::pending()).await
}
