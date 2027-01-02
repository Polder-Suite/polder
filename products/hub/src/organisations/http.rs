//! The routes to see the organisations, to switch and to rename your own.

use std::sync::Arc;

use axum::{Extension, Json, extract::State, http::StatusCode, response::Response};
use polder_core::{
    accounts, audit,
    auth::Actor,
    domain::Name,
    error::ApiError,
    http::Body,
    sign_in::{self, SignIn},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::store;

pub(super) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    actor.require_session("Only a person who is signed in has organisations to switch between")?;
    let mut connection = pool.acquire().await?;
    let items = store::list(&mut connection, &actor).await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rename {
    name: String,
}

/// Gives the organisation of this session another name. The products follow.
pub(super) async fn rename(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(asked): Body<Rename>,
) -> Result<Json<Value>, ApiError> {
    actor.require_session("Only a person who is signed in can rename an organisation")?;
    let (mut transaction, _) = accounts::begin_managing(&pool, &actor, sign_in.product).await?;
    let name = Name::parse("organisation", &asked.name)?;
    if !store::rename(&mut transaction, &actor.organisation_id, &name).await? {
        return Err(ApiError::conflict(
            "name_taken",
            "There is an organisation with this name already",
            "Choose another name",
        ));
    }
    let details = json!({ "name": name });
    audit::record(
        &mut transaction,
        &actor,
        "organisation.renamed",
        &actor.organisation_id,
        details,
    )
    .await?;
    transaction.commit().await?;
    Ok(Json(json!({ "name": name })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Switch {
    organisation: String,
}

/// Ends this session and starts one in another organisation.
pub(super) async fn switch(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(asked): Body<Switch>,
) -> Result<Response, ApiError> {
    actor.require_session("Only a person who is signed in can switch organisations")?;
    let mut transaction = pool.begin().await?;
    store::lock_accounts(&mut transaction).await?;
    let found = store::list(&mut transaction, &actor).await?;
    let found = found
        .into_iter()
        .find(|organisation| organisation.name == asked.organisation)
        .ok_or_else(|| {
            ApiError::not_found(
                "You are not in an organisation with this name",
                "Look up yours with GET /v1/session/organisations",
            )
        })?;
    let (new_actor, secret) = store::enter(&mut transaction, &sign_in, &found.person_id).await?;
    store::end_session(&mut transaction, &actor).await?;
    let key = actor.person()?;
    audit::record(&mut transaction, &actor, "session.ended", key, json!({})).await?;
    transaction.commit().await?;
    sign_in::signed_in(&pool, &sign_in, StatusCode::OK, &new_actor, &secret).await
}
