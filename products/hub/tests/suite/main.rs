//! Hub by itself, and Hub and products together. Then Hub runs on a real port, because
//! products call it.
#![allow(clippy::unwrap_used)]

mod access;
mod blocking;
mod fake_github;
mod forged;
mod github;
mod links;
mod lost;
mod product;
mod proxy;
mod secret;
mod setup;
mod sign_in;
mod site;
mod workspaces;
mod world;
