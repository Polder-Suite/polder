//! Many changes of items in one request.

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use polder_core::{
    auth::{Actor, ActorKind},
    error::ApiError,
    http::Body,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, PgPool};

use super::{
    actions::{Changes, NewItem, Saved, change, changer, create},
    domain::not_null,
    store::read,
};
use crate::shared::{begin_change, take};

const MAX_BATCH: usize = 100;
/// The most different items an agent may change in one batch.
const MAX_AGENT_CHANGES: usize = 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Batch {
    /// Read one by one, so that a mistake can name its place.
    operations: Vec<Value>,
}

enum Operation {
    Create(NewItem),
    Update {
        key: String,
        version: Option<i32>,
        status: Option<String>,
        changes: Changes,
    },
}

fn invalid_operation(error: serde_json::Error) -> ApiError {
    ApiError::invalid(
        error.to_string(),
        "Each operation is {\"create\": {...}} or {\"update\": {\"key\": \"PAY-1\", ...}}",
    )
}

fn operation(value: Value) -> Result<Operation, ApiError> {
    let mut object: Map<String, Value> =
        serde_json::from_value(value).map_err(invalid_operation)?;
    let create = object.remove("create");
    let update = object.remove("update");
    match (create, update, object.is_empty()) {
        (Some(new), None, true) => serde_json::from_value(new)
            .map(Operation::Create)
            .map_err(invalid_operation),
        (None, Some(update), true) => {
            let mut fields: Map<String, Value> =
                serde_json::from_value(update).map_err(invalid_operation)?;
            let key = take(&mut fields, "key")?;
            let version = take(&mut fields, "version")?;
            let status = take(&mut fields, "status")?;
            Ok(Operation::Update {
                key: not_null("key", key)?,
                version,
                status,
                changes: serde_json::from_value(fields.into()).map_err(invalid_operation)?,
            })
        }
        _ => Err(ApiError::invalid(
            "An operation is one create or one update",
            "Send {\"create\": {...}} or {\"update\": {\"key\": \"PAY-1\", ...}}",
        )),
    }
}

async fn run(
    connection: &mut PgConnection,
    actor: &Actor,
    operation: Operation,
) -> Result<Saved, ApiError> {
    match operation {
        Operation::Create(new) => create(connection, actor, new).await,
        Operation::Update {
            key,
            version,
            status,
            changes,
        } => {
            changer(actor)?;
            if let Some(version) = version {
                let current = read(connection, actor, &key).await?;
                if current.version != version {
                    return Err(ApiError::new(
                        StatusCode::PRECONDITION_FAILED,
                        "changed_by_someone_else",
                        format!("{key} was changed after you read it"),
                        "Read it again and send its new version",
                    ));
                }
            }
            change(connection, actor, &key, changes, status.as_deref()).await
        }
    }
}

/// The error answer with the place of the operation that failed.
fn at(index: usize, mut error: ApiError) -> Response {
    error.title = format!("Operation {index}: {}", error.title);
    let mut body = error.body();
    body["index"] = json!(index);
    (
        error.status,
        [("content-type", "application/problem+json")],
        body.to_string(),
    )
        .into_response()
}

/// All or nothing: the first operation that fails undoes the ones before it.
pub(super) async fn post(
    State(pool): State<PgPool>,
    actor: Actor,
    Body(batch): Body<Batch>,
) -> Result<Response, ApiError> {
    actor.require("items:write")?;
    if batch.operations.is_empty() || batch.operations.len() > MAX_BATCH {
        return Err(ApiError::invalid(
            format!("A batch has 1 to {MAX_BATCH} operations"),
            "Split it in smaller batches",
        ));
    }
    let mut operations = Vec::new();
    for (index, value) in batch.operations.into_iter().enumerate() {
        match operation(value) {
            Ok(operation) => operations.push(operation),
            Err(error) => return Ok(at(index, error)),
        }
    }
    if actor.kind == ActorKind::Agent {
        let mut changed: Vec<&str> = operations
            .iter()
            .filter_map(|operation| match operation {
                Operation::Update { key, .. } => Some(key.as_str()),
                Operation::Create(_) => None,
            })
            .collect();
        changed.sort_unstable();
        changed.dedup();
        if changed.len() > MAX_AGENT_CHANGES {
            return Err(ApiError::forbidden(
                "agent_not_allowed",
                format!("An agent cannot change more than {MAX_AGENT_CHANGES} items at once"),
                "Change fewer items, or ask the person you act for to do it",
            ));
        }
    }
    let mut transaction = begin_change(&pool, &actor).await?;
    let mut saved = Vec::new();
    for (index, operation) in operations.into_iter().enumerate() {
        match run(&mut transaction, &actor, operation).await {
            Ok(item) => saved.push(item),
            Err(error) if error.status.is_server_error() => return Err(error),
            // Dropping the transaction undoes everything.
            Err(error) => return Ok(at(index, error)),
        }
    }
    transaction.commit().await?;
    Ok(Json(json!({ "items": saved })).into_response())
}
