//! Serves the web app of a product, which is built into the program.

use axum::{
    http::{HeaderValue, Method, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::EmbeddedFile;

use crate::error::unknown_path;

/// Finds a file of the web app by its path.
pub type Files = fn(&str) -> Option<EmbeddedFile>;

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; object-src 'none'; \
     base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

const NOT_BUILT: &str = "The screens are not built yet. Run `just setup` and start again.\n\
     The API on /v1 and MCP on /mcp work without them.\n";

/// Handles every path that is not part of the API. `base` is the path of the product's
/// public address, see [`crate::sign_in::SignIn::base_path`].
pub(crate) async fn serve(files: Files, base: &str, method: Method, uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let mut segments = path.split('/');
    let for_programs = matches!(
        segments.next(),
        Some("v1" | "mcp" | "health" | ".well-known")
    );
    if for_programs || !matches!(method, Method::GET | Method::HEAD) {
        return unknown_path().await.into_response();
    }
    if let Some(file) = files(path) {
        return answer(base, path, file);
    }
    if path
        .rsplit('/')
        .next()
        .is_some_and(|name| name.contains('.'))
    {
        return unknown_path().await.into_response();
    }
    // The web app has its own paths, and shows the right screen after a reload.
    match files("index.html") {
        Some(file) => answer(base, "index.html", file),
        None => ([(header::CACHE_CONTROL, "no-cache")], NOT_BUILT).into_response(),
    }
}

/// The screens are built with addresses that start with `./`, which would break below a
/// page such as `/alerts/1`. So they get the full path, and the screens are told the base.
fn with_base(page: &[u8], base: &str) -> Vec<u8> {
    let page = String::from_utf8_lossy(page).replace("=\"./", &format!("=\"{base}/"));
    if base.is_empty() {
        return page.into_bytes();
    }
    let meta = format!("<head>\n<meta name=\"polder-base\" content=\"{base}\">");
    page.replacen("<head>", &meta, 1).into_bytes()
}

fn answer(base: &str, path: &str, file: EmbeddedFile) -> Response {
    // The name of an asset holds a hash of its content, so it never changes.
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let mut content_type = file.metadata.mimetype().to_owned();
    if content_type.starts_with("text/") {
        content_type.push_str("; charset=utf-8");
    }
    let headers = [
        (header::CACHE_CONTROL, cache.to_owned()),
        (header::CONTENT_TYPE, content_type),
    ];
    if path == "index.html" {
        return (headers, with_base(&file.data, base)).into_response();
    }
    (headers, file.data).into_response()
}

/// Middleware for every answer.
pub(crate) async fn protect(mut response: Response) -> Response {
    let headers = response.headers_mut();
    // API answers can hold private data, so nothing on the way may keep a copy.
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // With `no-referrer` some browsers send `Origin: null`, and sign-in checks Origin.
        (header::REFERRER_POLICY, "same-origin"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}
