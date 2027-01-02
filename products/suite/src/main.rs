//! Every Polder product in one program under one address, see the library.

use anyhow::{Context, bail};
use polder_core::{database, logging, server};
use polder_suite::{PRODUCTS, Settings, Suite};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    logging::init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let lookup = |name: &str| std::env::var(name).ok();
    match arguments.as_slice() {
        [] => serve(Settings::from_lookup(lookup)?).await,
        [id, rest @ ..] if server::is_command(rest) => {
            println!("{}", command(id, rest, lookup).await?);
            Ok(())
        }
        _ => bail!("{}", usage()),
    }
}

/// `token` of Hub or `sign-in` of one product. It needs no sign-in provider, unlike the
/// server.
async fn command(
    id: &str,
    arguments: &[&str],
    lookup: impl Fn(&str) -> Option<String>,
) -> anyhow::Result<String> {
    let Some(at) = PRODUCTS.iter().position(|product| product.id() == id) else {
        bail!("{}", usage());
    };
    let product = PRODUCTS[at];
    let (public_url, databases) = polder_suite::places(&lookup)?;
    let options = &databases[at];
    let pool = database::pool(options.clone());
    let program = format!("polder-suite {}", product.id());
    let address = polder_suite::address(product, &public_url);
    // Which accounts at a provider count, when one is set.
    let set = |name| lookup(name).filter(|value: &String| !value.is_empty());
    let provider =
        set("OIDC_ISSUER").or_else(|| set("GITHUB_CLIENT_ID").map(|_| "github".to_owned()));
    let provider = provider.as_deref();
    server::command(
        product, &program, options, &pool, &address, provider, arguments,
    )
    .await
}

async fn serve(settings: Settings) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(settings.listen_addr).await?;
    tracing::info!("Polder Suite listens on {}", settings.public_url);
    let mut suite = Suite::start(settings)?;
    let server = axum::serve(listener, suite.router.clone());
    // When either one stops, the whole process stops, so that it gets restarted.
    tokio::select! {
        result = server => result.context("the server stopped"),
        result = suite.failed() => result,
    }
}

fn usage() -> String {
    let ids: Vec<&str> = PRODUCTS.iter().map(|product| product.id()).collect();
    format!(
        "usage:
  polder-suite                          start every product
  polder-suite hub token <organisation> <kind> <name> <permissions>
      Makes a token for Hub. `all` gives every permission. Tokens for the products
      are made on the API tokens page.
  polder-suite <product> sign-in <person> [organisation]
      Prints a sign-in link for one product.
  product is one of: {}",
        ids.join(", ")
    )
}
