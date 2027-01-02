//! Many changes of items in one request: `POST /v1/items/batch`.

use super::{
    change_item::{Changes, change},
    create_item::{NewItem, create},
};
use crate::{
    domain::item::{ItemKey, not_null},
    shared::{begin_change, take},
};
use axum::response::Response;
use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use polder_core::{auth::Actor, error::ApiError, http::Body};
use serde::Deserialize;
use serde_json::Map;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

const MAX_BATCH: usize = 100;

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
) -> Result<Value, ApiError> {
    match operation {
        Operation::Create(new) => Ok(json!(create(connection, actor, new).await?)),
        Operation::Update {
            key,
            version,
            status,
            changes,
        } => {
            changer(actor)?;
            if let Some(version) = version
                && read_version(connection, actor, &key).await? != version
            {
                return Err(ApiError::new(
                    StatusCode::PRECONDITION_FAILED,
                    "changed_by_someone_else",
                    format!("{key} was changed after you read it"),
                    "Read it again and send its new version",
                ));
            }
            Ok(json!(
                change(connection, actor, &key, changes, status.as_deref()).await?
            ))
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
pub(super) async fn handle(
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

/// The version of an item that the actor can see.
async fn read_version(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<i32, ApiError> {
    let item = ItemKey::parse(key).ok_or_else(|| unknown(key))?;
    let version: Option<i32> = sqlx::query_scalar(
        "SELECT i.version FROM items i
         JOIN projects p ON p.organisation_id = i.organisation_id AND p.key = i.project
         WHERE i.organisation_id = $1 AND i.project = $2 AND i.number = $3
           AND ($4::text[] IS NULL OR p.workspace_id = ANY($4))",
    )
    .bind(&actor.organisation_id)
    .bind(&item.project)
    .bind(item.number)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    version.ok_or_else(|| unknown(key))
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items?q={text}",
    )
}

/// Who may change what exists: a person, or an agent acting for one.
fn changer(actor: &Actor) -> Result<(), ApiError> {
    actor.require("items:write")?;
    actor.person()?;
    Ok(())
}
