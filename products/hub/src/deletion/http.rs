//! The routes to delete an account.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use polder_core::{auth::Actor, error::ApiError, http::Body, sign_in::SignIn};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::{domain, store};
use crate::organisations;

fn require_person(actor: &Actor) -> Result<(), ApiError> {
    actor.require_session("Only a person who is signed in can delete their account")
}

/// What deleting would do, to show before it happens.
pub(super) async fn preview(
    State(pool): State<PgPool>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    require_person(&actor)?;
    let mut transaction = pool.begin().await?;
    let people = store::mine(&mut transaction, &actor).await?;
    let mut organisations = store::outcomes(&mut transaction, &people).await?;
    organisations.sort_by(|one, two| one.name.cmp(&two.name));
    Ok(Json(json!({ "organisations": organisations })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Delete {
    /// The names of the organisations that go as a whole, as the preview said them.
    delete_organisations: Vec<String>,
}

pub(super) async fn delete(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(asked): Body<Delete>,
) -> Result<Response, ApiError> {
    require_person(&actor)?;
    let mut transaction = pool.begin().await?;
    // So that no sign-in or invitation adds an organisation in the meantime.
    organisations::lock_accounts(&mut transaction).await?;
    let people = store::mine(&mut transaction, &actor).await?;
    let found = store::outcomes(&mut transaction, &people).await?;
    domain::check(&found, &asked.delete_organisations)?;
    for outcome in &found {
        store::delete(&mut transaction, outcome).await?;
    }
    transaction.commit().await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    sign_in.clear_session_cookie(&mut response)?;
    Ok(response)
}
