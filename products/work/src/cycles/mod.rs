//! Cycles: a planned stretch of work in one project.

mod domain;
mod http;
mod store;

use axum::{
    Router,
    routing::{get, post},
};
use polder_core::error::ApiError;
use sqlx::{PgConnection, PgPool};

pub(crate) use domain::CycleId;
use domain::State;
use store::Cycle;

use crate::projects::ProjectKey;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/projects/{key}/cycles", get(http::list).post(http::post))
        .route(
            "/projects/{key}/cycles/{id}",
            get(http::get).patch(http::patch),
        )
        .route("/projects/{key}/cycles/{id}/start", post(http::start))
        .route("/projects/{key}/cycles/{id}/complete", post(http::complete))
}

/// The cycle must be able to take items.
pub(crate) async fn open(
    connection: &mut PgConnection,
    organisation_id: &str,
    project: &ProjectKey,
    id: &str,
) -> Result<CycleId, ApiError> {
    let cycle = store::read(connection, organisation_id, project, id)
        .await?
        .ok_or_else(|| {
            ApiError::invalid(
                format!("{project} has no cycle {id}"),
                format!("Find it with GET /v1/projects/{project}/cycles, or leave cycle out"),
            )
        })?;
    refuse_completed(&cycle)?;
    Ok(cycle.id)
}

fn refuse_completed(cycle: &Cycle) -> Result<(), ApiError> {
    if cycle.state != State::Completed {
        return Ok(());
    }
    Err(ApiError::conflict(
        "cycle_completed",
        format!("The cycle {} is completed", cycle.name),
        format!(
            "Use a cycle that is not completed, or plan one with POST /v1/projects/{}/cycles",
            cycle.project
        ),
    ))
}
