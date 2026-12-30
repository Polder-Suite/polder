//! Log output.

use tracing_subscriber::EnvFilter;

/// Logs to standard output. `RUST_LOG` sets the level, `info` by default.
pub fn init() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}
