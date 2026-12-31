#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Docs has no background work yet.
    polder_core::server::run(&polder_docs::PRODUCT, |_| std::future::pending()).await
}
