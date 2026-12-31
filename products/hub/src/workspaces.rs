//! The workspaces of an organisation. Only Hub makes and changes them, and the products
//! copy them. Listing them is the same as in every product.

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    routing::{post, put},
};
use polder_core::{
    accounts::begin_managing,
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, check_key, check_name},
    id,
    sign_in::SignIn,
    workspaces::{self, Workspace},
};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;
use std::sync::Arc;

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/workspaces/{key}", put(save))
        .route("/workspaces/{key}/archive", post(archive))
        .route("/workspaces/{key}/restore", post(restore))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewWorkspace {
    name: String,
}

/// Makes a workspace, or gives one another name. The key never changes.
async fn save(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewWorkspace>,
) -> Result<Json<Workspace>, ApiError> {
    // One at a time per organisation, so that nothing changes in between.
    let (mut transaction, _) = begin_managing(&pool, &actor, sign_in.product).await?;
    check_key("workspace", &key)?;
    let name = check_name("name", &new.name)?;
    sqlx::query(
        "INSERT INTO workspaces AS w (id, organisation_id, key, name) VALUES ($1, $2, $3, $4)
         ON CONFLICT (organisation_id, key)
         DO UPDATE SET name = excluded.name, version = w.version + 1
         WHERE w.name <> excluded.name",
    )
    .bind(id::new("wsk"))
    .bind(&actor.organisation_id)
    .bind(&key)
    .bind(name)
    .execute(&mut *transaction)
    .await?;
    let details = json!({ "name": name });
    audit::record(&mut transaction, &actor, "workspace.saved", &key, details).await?;
    let saved = workspaces::find(&mut transaction, &actor.organisation_id, &key).await?;
    transaction.commit().await?;
    Ok(Json(saved))
}

async fn archive(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Workspace>, ApiError> {
    set_archived(&pool, &sign_in, &actor, &key, true).await
}

async fn restore(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Workspace>, ApiError> {
    set_archived(&pool, &sign_in, &actor, &key, false).await
}

async fn set_archived(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &Actor,
    key: &str,
    archived: bool,
) -> Result<Json<Workspace>, ApiError> {
    let (mut transaction, _) = begin_managing(pool, actor, sign_in.product).await?;
    let organisation = &actor.organisation_id;
    let found = workspaces::find(&mut transaction, organisation, key)
        .await
        .map_err(|_| {
            ApiError::not_found(
                format!("There is no workspace {key:?}"),
                "Look up the keys with GET /v1/workspaces",
            )
        })?;
    if found.archived == archived {
        return Ok(Json(found));
    }
    if archived {
        let others: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM workspaces
             WHERE organisation_id = $1 AND id <> $2 AND archived_at IS NULL)",
        )
        .bind(organisation)
        .bind(&found.id)
        .fetch_one(&mut *transaction)
        .await?;
        if !others {
            return Err(ApiError::conflict(
                "last_workspace",
                "This is the only workspace that is not archived",
                "Make or restore another one first",
            ));
        }
    }
    sqlx::query(
        "UPDATE workspaces SET archived_at = CASE WHEN $3 THEN now() END, version = version + 1
         WHERE organisation_id = $1 AND id = $2",
    )
    .bind(organisation)
    .bind(&found.id)
    .bind(archived)
    .execute(&mut *transaction)
    .await?;
    let action = if archived {
        "workspace.archived"
    } else {
        "workspace.restored"
    };
    audit::record(&mut transaction, actor, action, key, json!({})).await?;
    let saved = workspaces::find(&mut transaction, organisation, key).await?;
    transaction.commit().await?;
    Ok(Json(saved))
}
