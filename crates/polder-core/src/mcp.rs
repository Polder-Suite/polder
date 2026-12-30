//! A small MCP server over streamable HTTP. It keeps no sessions and answers
//! every request with plain JSON, which the protocol allows.

use std::future::Future;

use axum::{
    Json,
    body::Bytes,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::{auth::Actor, error::ApiError};

/// Newest first.
const PROTOCOL_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
    pub read_only: bool,
}

pub trait ToolServer: Send + Sync {
    fn name(&self) -> &'static str;
    fn instructions(&self) -> &'static str;
    fn tools(&self) -> Vec<Tool>;
    /// Only called with a name from [`ToolServer::tools`].
    fn call(
        &self,
        actor: &Actor,
        tool: &str,
        arguments: Value,
    ) -> impl Future<Output = Result<Value, ApiError>> + Send;
}

pub async fn handle(
    server: &impl ToolServer,
    actor: &Actor,
    headers: &HeaderMap,
    body: Bytes,
) -> Response {
    // Only browsers send Origin. MCP clients do not run in one, a hostile page does.
    if headers.contains_key(header::ORIGIN) {
        return ApiError::forbidden(
            "browser_not_allowed",
            "MCP does not accept requests from a web page",
            "Connect from an MCP client",
        )
        .into_response();
    }
    let Ok(message) = serde_json::from_slice::<Value>(&body) else {
        return failure(Value::Null, -32700, "This is not valid JSON");
    };
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return failure(Value::Null, -32600, "Send one request with a method");
    };
    // A message without an id is a notification and gets no answer.
    let Some(id) = message.get("id").cloned() else {
        return StatusCode::ACCEPTED.into_response();
    };
    let params = message.get("params").cloned().unwrap_or_default();
    match method {
        "initialize" => success(id, initialize(server, &params)),
        "ping" => success(id, json!({})),
        "tools/list" => success(id, list(server)),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default();
            if !server.tools().iter().any(|tool| tool.name == name) {
                return failure(id, -32602, &format!("There is no tool named {name:?}"));
            }
            let arguments = match &params["arguments"] {
                Value::Null => json!({}),
                arguments => arguments.clone(),
            };
            let (content, is_error) = match server.call(actor, name, arguments).await {
                Ok(content) => (content, false),
                Err(error) => (error.body(), true),
            };
            success(
                id,
                json!({
                    "content": [{ "type": "text", "text": content.to_string() }],
                    "isError": is_error,
                }),
            )
        }
        _ => failure(id, -32601, "This method is not supported"),
    }
}

fn initialize(server: &impl ToolServer, params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or_default();
    let version = PROTOCOL_VERSIONS
        .into_iter()
        .find(|version| *version == asked)
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": server.name(), "version": env!("CARGO_PKG_VERSION") },
        "instructions": server.instructions(),
    })
}

fn list(server: &impl ToolServer) -> Value {
    let tools: Vec<Value> = server
        .tools()
        .into_iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": tool.input_schema,
                "annotations": { "readOnlyHint": tool.read_only },
            })
        })
        .collect();
    json!({ "tools": tools })
}

/// Reads the arguments of a tool.
pub fn parse<T: DeserializeOwned>(arguments: Value) -> Result<T, ApiError> {
    serde_json::from_value(arguments).map_err(|error| {
        ApiError::invalid(error.to_string(), "Check the arguments against the schema")
    })
}

fn success(id: Value, result: Value) -> Response {
    Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}

fn failure(id: Value, code: i32, message: &str) -> Response {
    let error = json!({ "code": code, "message": message });
    Json(json!({ "jsonrpc": "2.0", "id": id, "error": error })).into_response()
}
