//! The routes that list the products, and those for the servers of the products.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use polder_core::{
    auth::{self, Actor},
    error::ApiError,
    http::Body,
    sign_in::SignIn,
    theme,
};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{Configured, configured, store};

pub(super) async fn list(
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    actor.require(crate::USE)?;
    let items: Vec<Configured> = configured(sign_in.products()).collect();
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

/// The answer for a call without `SUITE_SECRET`, or nothing when it is right.
pub(crate) fn refused(sign_in: &SignIn, headers: &HeaderMap) -> Result<Option<Response>, ApiError> {
    let secret = auth::bearer(headers).unwrap_or_default();
    if sign_in.suite_secret()?.matches(secret) {
        return Ok(None);
    }
    sign_in.count_wrong(b"product").map_or_else(
        || {
            Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "wrong_secret",
                "This Hub does not accept the secret",
                "Set the same SUITE_SECRET for Hub and every product",
            ))
        },
        |answer| Ok(Some(answer)),
    )
}

/// For the server of a product, so that someone there can give people access and see who
/// was blocked.
pub(super) async fn people(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(answer) = refused(&sign_in, &headers)? {
        return Ok(answer);
    }
    let people = store::people(&pool).await?;
    let deleted = store::deleted_organisations(&pool).await?;
    Ok(Json(json!({ "people": people, "deleted_organisations": deleted })).into_response())
}

/// For the server of a product, which keeps a copy of them.
pub(super) async fn workspaces(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(answer) = refused(&sign_in, &headers)? {
        return Ok(answer);
    }
    let workspaces = polder_core::workspaces::all_for_products(&pool).await?;
    Ok(Json(workspaces).into_response())
}

/// For the server of a product, when someone chooses a theme there.
pub(super) async fn set_theme(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Path(subject): Path<String>,
    Body(choice): Body<theme::Choice>,
) -> Result<Response, ApiError> {
    if let Some(answer) = refused(&sign_in, &headers)? {
        return Ok(answer);
    }
    let mut connection = pool.acquire().await?;
    if !store::is_known(&mut connection, &subject).await? {
        return Err(ApiError::not_found(
            "There is no such person",
            "Sign in to the product again",
        ));
    }
    theme::save(&mut connection, &subject, choice.theme).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
