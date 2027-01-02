//! One folder for each group of features, and in it one file for each use case.
//!
//! A use case has its request, its handler, its MCP tool and its queries. Use cases share
//! no code: what two of them need, both have. Only an action that is defined as another
//! action calls it, as saving a service saves an item of kind `service`.

pub(crate) mod changes;
pub(crate) mod items;
pub(crate) mod relations;
pub(crate) mod services;
pub(crate) mod sources;
pub(crate) mod teams;
