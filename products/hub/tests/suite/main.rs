//! Hub and products together. Hub runs on a real port, because products call it.
#![allow(clippy::unwrap_used)]

mod connect;
mod forged;
mod product;
mod sign_in;
mod world;
