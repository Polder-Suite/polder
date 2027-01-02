//! A product with nothing of its own.

use std::sync::Arc;

use axum::Router;
use polder_core::{
    auth::Actor,
    error::ApiError,
    mcp::{Tool, ToolServer},
    server::{self, Product},
    sign_in::SignIn,
};
use rust_embed::RustEmbed;
use serde_json::Value;
use sqlx::{PgPool, migrate::Migrator};

#[derive(RustEmbed)]
#[folder = "tests/suite/web"]
struct Web;

macro_rules! product {
    ($name:literal, $command:literal) => {
        Product {
            name: $name,
            command: $command,
            permissions: &["people:read", "people:write", "accounts:write"],
            migrations: || Migrator::DEFAULT,
            erasure: polder_core::erasure::Erasure::NONE,
            limits: &[],
            router,
            web: Web::get,
        }
    };
}

// The commands of the real ones, because Hub knows its products by them.
pub const ON_CALL: Product = product!("Test On-call", "polder-on-call");
pub const CATALOG: Product = product!("Test Catalog", "polder-catalog");
pub const WORK: Product = product!("Test Work", "polder-work");
pub const DOCS: Product = product!("Test Docs", "polder-docs");

fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    server::router(pool, sign_in, Router::new(), NoTools)
}

#[derive(Clone)]
struct NoTools;

impl ToolServer for NoTools {
    fn name(&self) -> &'static str {
        "test"
    }

    fn instructions(&self) -> &'static str {
        ""
    }

    fn tools(&self) -> Vec<Tool> {
        Vec::new()
    }

    async fn call(&self, _: &Actor, _: &str, _: Value) -> Result<Value, ApiError> {
        Err(ApiError::not_found("Unknown tool", "Use tools/list"))
    }
}
