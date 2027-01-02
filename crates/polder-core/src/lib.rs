//! Shared by every Polder product. Changes here need their own approved task.

pub mod access;
pub mod accounts;
pub mod audit;
pub mod auth;
pub mod config;
pub mod database;
pub mod domain;
pub mod erasure;
pub mod error;
pub mod http;
pub mod hub;
pub mod id;
pub mod idempotency;
pub mod limiter;
pub mod limits;
pub mod logging;
pub mod mcp;
pub mod people;
pub mod server;
pub mod sign_in;
pub mod suite;
pub mod theme;
mod tokens;
pub mod web;
pub mod workspaces;
