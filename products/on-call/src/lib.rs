//! Polder On-call.

pub mod api;
pub mod escalation;
pub mod rotation;
pub mod tools;
pub mod worker;

use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    middleware::{from_fn_with_state, map_response},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use polder_core::{auth, database, error, idempotency, mcp};
use serde_json::{Value, json};
use sqlx::{PgPool, migrate::Migrator};

use crate::api::{alerts, events, on_call, people, policies, schedules};

pub fn migrations() -> Migrator {
    sqlx::migrate!()
}

pub fn router(pool: PgPool) -> Router {
    let api = Router::new()
        .route("/events", post(events::receive))
        .route("/on-call", get(on_call::get))
        .route("/alerts", get(alerts::list))
        .route("/alerts/{id}", get(alerts::get))
        .route("/alerts/{id}/timeline", get(alerts::get_timeline))
        .route("/alerts/{id}/acknowledge", post(alerts::post_acknowledge))
        .route("/alerts/{id}/escalate", post(alerts::escalate))
        .route("/alerts/{id}/resolve", post(alerts::resolve))
        .route("/people", get(people::list))
        .route("/people/{key}", axum::routing::put(people::put))
        .route("/schedules/{id}", get(schedules::get).put(schedules::put))
        .route("/schedules/{id}/overrides", post(schedules::add_override))
        .route(
            "/escalation-policies/{id}",
            get(policies::get).put(policies::put),
        )
        .route_layer(from_fn_with_state(pool.clone(), idempotency::replay));
    Router::new()
        .nest("/v1", api)
        .route("/mcp", post(mcp_request))
        // Everything above needs a token.
        .route_layer(from_fn_with_state(pool.clone(), auth::authenticate))
        .route("/health", get(health))
        .method_not_allowed_fallback(error::unknown_method)
        .fallback(error::unknown_path)
        .layer(map_response(no_store))
        .with_state(pool)
}

/// Answers can hold private data, so nothing on the way may keep a copy.
async fn no_store(mut response: Response) -> Response {
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

async fn mcp_request(
    State(pool): State<PgPool>,
    actor: auth::Actor,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    mcp::handle(&tools::Tools { pool }, &actor, &headers, body)
        .await
        .into_response()
}

async fn health(State(pool): State<PgPool>) -> (StatusCode, Json<Value>) {
    if database::is_reachable(&pool).await {
        (StatusCode::OK, Json(json!({ "status": "ok" })))
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "unavailable" })),
        )
    }
}
