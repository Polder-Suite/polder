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
            router,
            web: Web::get,
        }
    };
}

pub const WORK: Product = product!("Test Work", "test-work");
pub const CATALOG: Product = product!("Test Catalog", "test-catalog");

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
