//! What the program shows while it has no sign-in provider. The addresses that a provider
//! asks for are often only known once the program runs, so it starts and explains them
//! instead of stopping. Nothing else works then, and no database is used.

use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, header},
    response::{Html, IntoResponse},
    routing::get,
};
use serde_json::json;

const PAGE: &str = include_str!("setup.html");

const WITH_CODE: &str = "Polder then asks for a setup code. It is in the log of the server.";
const WITHOUT_CODE: &str = "You can then log in and make your organisation.";

/// `public_url` has no slash at the end. Shows only that address, never a setting.
pub fn router(public_url: &str, open_sign_up: bool) -> Router {
    let next = if open_sign_up {
        WITHOUT_CODE
    } else {
        WITH_CODE
    };
    let page = PAGE
        .replace("{address}", &escape(public_url))
        .replace("{next}", next);
    Router::new()
        // 200, because a host only shows a program to people once it is healthy.
        .route(
            "/health",
            get(|| async { Json(json!({ "status": "setup" })) }),
        )
        .fallback(show)
        .with_state(page)
}

/// On every path, and never as a success: a script must not think that its call worked.
async fn show(State(page): State<String>) -> impl IntoResponse {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; \
                 form-action 'none'; frame-ancestors 'none'",
            ),
        ],
        Html(page),
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
