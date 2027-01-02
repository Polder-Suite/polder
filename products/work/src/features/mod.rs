//! One folder for each group of features, and in it one file for each use case.
//!
//! A use case has its request, its handler, its MCP tool and its queries. Use cases share
//! no code: what two of them need, both have. Only an action that is defined as other
//! actions calls them, as a batch does.

pub(crate) mod board;
pub(crate) mod comments;
pub(crate) mod cycles;
pub(crate) mod history;
pub(crate) mod items;
pub(crate) mod projects;
