#[tokio::main]
async fn main() -> anyhow::Result<()> {
    polder_core::server::run(&polder_on_call::PRODUCT, polder_on_call::work).await
}
