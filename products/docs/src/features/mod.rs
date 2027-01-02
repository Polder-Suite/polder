//! One folder for each group of features, and in it one file for each use case.
//!
//! A use case has its request, its handler, its MCP tool and its queries. Use cases share
//! no code: what two of them need, both have.

pub(crate) mod collections;
pub(crate) mod pages;
pub(crate) mod revisions;
pub(crate) mod search;
pub(crate) mod suggestions;
