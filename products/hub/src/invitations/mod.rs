//! Invitations: a link that lets whoever opens it continue with the sign-in provider as a
//! person who has no account there linked. That is someone new, or someone who cannot sign
//! in anymore, such as after a change of provider. An account that exists keeps its
//! permissions.
//!
//! Whoever makes a link for someone can also use it, and so become that person.
//! That is why it has its own permission, never goes to someone with more
//! permissions than the maker, and is refused for agents.
//!
//! Accepting one happens in [`crate::provider`], because it needs to know who is there.

mod domain;
mod http;
mod store;

use axum::{
    Router,
    routing::{get, post, put},
};
use sqlx::PgPool;

pub(crate) use domain::{LinkHash, not_valid};
pub(crate) use store::{
    Invitation, end_for_and_made_by, end_made_by, find_open, invited_to, use_up,
};

/// These are `PUT` and not `POST` on purpose. With an `Idempotency-Key` the
/// answer to a `POST` is stored, which would keep the secret of a link.
pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/people/unlinked", get(http::unlinked))
        .route(
            "/people/{key}/sign-in-link",
            put(http::make_link).delete(http::withdraw_link),
        )
}

/// For someone who cannot sign in yet. Here an `Idempotency-Key` does nothing.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new().route("/sign-in-links/look-up", post(http::look_up))
}
