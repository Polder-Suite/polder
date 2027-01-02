//! Hub by itself, and Hub and products together. Then Hub runs on a real port, because
//! products call it.
#![allow(clippy::unwrap_used)]

mod access;
mod blocking;
mod deletion;
mod fake_github;
mod fake_oidc;
mod forged;
mod github;
mod links;
mod lost;
mod oidc;
mod organisations;
mod product;
mod proxy;
mod roles;
mod secret;
mod setup;
mod sign_in;
mod site;
mod terms;
mod theme;
mod tokens;
mod upgrade;
mod workspaces;
mod world;
