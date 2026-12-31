#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Hub only answers. It never calls a product.
    polder_core::server::run(&polder_hub::PRODUCT, |_| std::future::pending()).await
}
