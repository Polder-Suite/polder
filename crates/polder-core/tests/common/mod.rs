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
#[folder = "tests/web"]
struct Web;

pub const PRODUCT: Product = Product {
    name: "Polder Test",
    command: "polder-test",
    permissions: &["people:read", "people:write", "accounts:write"],
    migrations: || Migrator::DEFAULT,
    erasure: polder_core::erasure::Erasure::NONE,
    limits: &[],
    router,
    web: Web::get,
};

fn router(pool: PgPool, sign_in: Arc<SignIn>) -> Router {
    server::router(pool, sign_in, Router::new(), NoTools)
}

#[derive(Clone)]
struct NoTools;

impl ToolServer for NoTools {
    fn name(&self) -> &'static str {
        "polder-test"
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
