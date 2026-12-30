#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Catalog has no background work yet.
    polder_core::server::run(&polder_catalog::PRODUCT, |_| std::future::pending()).await
}
