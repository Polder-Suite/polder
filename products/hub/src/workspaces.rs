//! The workspaces of an organisation and who is in them. Only Hub makes and changes
//! them, and the products copy them. Listing them is the same as in every product.
//!
//! Organisation admins do everything. A workspace admin renames it, manages its members
//! and makes it private or open.

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post, put},
};
use polder_core::{
    accounts::{self, begin_managing},
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, check_key, check_name},
    id,
    sign_in::SignIn,
    workspaces::{self, Workspace},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use std::sync::Arc;

use crate::roles::Role;

/// What someone needs who manages accounts.
const MANAGE: &str = "accounts:write";

pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/workspaces/{key}", put(save))
        .route("/workspaces/{key}/archive", post(archive))
        .route("/workspaces/{key}/restore", post(restore))
        .route("/workspaces/{key}/members", get(members))
        .route(
            "/workspaces/{key}/members/{person}",
            put(set_member).delete(remove_member),
        )
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no workspace {key:?}"),
        "Look up the keys with GET /v1/workspaces",
    )
}

/// The workspace with this key that the actor can see.
async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Workspace, ApiError> {
    workspaces::find(connection, actor, key)
        .await
        .map_err(|_| unknown(key))
}

async fn is_workspace_admin(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM workspace_members m
         JOIN people p ON p.id = m.subject AND p.organisation_id = m.organisation_id
         WHERE m.workspace_id = $1 AND m.role = 'admin'
           AND p.organisation_id = $2 AND p.key = $3)",
    )
    .bind(workspace_id)
    .bind(&actor.organisation_id)
    .bind(&actor.person_key)
    .fetch_one(connection)
    .await
}

/// For what an organisation admin or an admin of this workspace may do. One at a time per
/// organisation, so that what is checked here still holds when it is saved.
async fn begin_running(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &Actor,
    key: &str,
) -> Result<(Transaction<'static, Postgres>, Workspace), ApiError> {
    actor.refuse_agent()?;
    if actor.require(MANAGE).is_ok() {
        let (mut transaction, _) = begin_managing(pool, actor, sign_in.product).await?;
        let workspace = find(&mut transaction, actor, key).await?;
        return Ok((transaction, workspace));
    }
    actor.require_session("Only a person who is signed in can change a workspace")?;
    let mut transaction = pool.begin().await?;
    accounts::lock(&mut transaction, &actor.organisation_id).await?;
    let workspace = find(&mut transaction, actor, key).await?;
    if !is_workspace_admin(&mut transaction, actor, &workspace.id).await? {
        return Err(ApiError::forbidden(
            "missing_permission",
            "Only an admin of this workspace or of the organisation can do this",
            "Ask one of them",
        ));
    }
    Ok((transaction, workspace))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewWorkspace {
    name: String,
    /// Leaving it out keeps what it is, and makes a new one open.
    private: Option<bool>,
}

/// Makes a workspace, or changes one. The key never changes.
async fn save(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewWorkspace>,
) -> Result<Json<Value>, ApiError> {
    check_key("workspace", &key)?;
    let name = &check_name("name", &new.name)?;
    let mut transaction = if actor.require(MANAGE).is_ok() {
        begin_managing(&pool, &actor, sign_in.product).await?.0
    } else {
        // Only an organisation admin makes one, and one that cannot be seen is answered
        // like a new one.
        let mut connection = pool.acquire().await?;
        if find(&mut connection, &actor, &key).await.is_err() {
            actor.require(MANAGE)?;
        }
        drop(connection);
        begin_running(&pool, &sign_in, &actor, &key).await?.0
    };
    let added: bool = sqlx::query_scalar(
        "INSERT INTO workspaces AS w (id, organisation_id, key, name, is_private)
         VALUES ($1, $2, $3, $4, coalesce($5, false))
         ON CONFLICT (organisation_id, key)
         DO UPDATE SET name = excluded.name, is_private = coalesce($5, w.is_private),
             version = w.version + 1
         RETURNING xmax = 0",
    )
    .bind(id::new("wsk"))
    .bind(&actor.organisation_id)
    .bind(&key)
    .bind(name)
    .bind(new.private)
    .fetch_one(&mut *transaction)
    .await?;
    if added {
        // Whoever makes a workspace is its admin.
        sqlx::query(
            "INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
             SELECT w.organisation_id, w.id, p.id, 'admin' FROM workspaces w
             JOIN people p ON p.organisation_id = w.organisation_id AND p.key = $3
             WHERE w.organisation_id = $1 AND w.key = $2",
        )
        .bind(&actor.organisation_id)
        .bind(&key)
        .bind(actor.person()?)
        .execute(&mut *transaction)
        .await?;
    }
    let details = json!({ "name": name, "private": new.private });
    audit::record(&mut transaction, &actor, "workspace.saved", &key, details).await?;
    let saved: Saved = sqlx::query_as(
        "SELECT key, name, archived_at IS NOT NULL AS archived, is_private AS private
         FROM workspaces WHERE organisation_id = $1 AND key = $2",
    )
    .bind(&actor.organisation_id)
    .bind(&key)
    .fetch_one(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(Json(json!(saved)))
}

/// Like [`Workspace`], for one that was made in this request.
#[derive(Serialize, sqlx::FromRow)]
struct Saved {
    key: String,
    name: String,
    archived: bool,
    private: bool,
    #[sqlx(skip)]
    can_change: CanChange,
}

/// Whoever saves a workspace may change what is in it.
#[derive(Serialize)]
#[serde(transparent)]
struct CanChange(bool);

impl Default for CanChange {
    fn default() -> Self {
        Self(true)
    }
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
    let found = find(&mut transaction, actor, key).await?;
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
    let saved = find(&mut transaction, actor, key).await?;
    transaction.commit().await?;
    Ok(Json(saved))
}

#[derive(Serialize, sqlx::FromRow)]
struct Member {
    key: String,
    name: String,
    role: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct Other {
    key: String,
    name: String,
}

/// Who is in a workspace. Whoever may manage it also gets who could be added.
async fn members(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Value>, ApiError> {
    actor.person()?;
    let mut connection = pool.acquire().await?;
    let workspace = find(&mut connection, &actor, &key).await?;
    let items: Vec<Member> = sqlx::query_as(
        "SELECT p.key, p.name, m.role FROM workspace_members m
         JOIN people p ON p.id = m.subject AND p.organisation_id = m.organisation_id
         WHERE m.workspace_id = $1
         ORDER BY lower(p.name), p.key",
    )
    .bind(&workspace.id)
    .fetch_all(&mut *connection)
    .await?;
    let can_manage = actor.require(MANAGE).is_ok()
        || is_workspace_admin(&mut connection, &actor, &workspace.id).await?;
    let others: Vec<Other> = if can_manage {
        sqlx::query_as(
            "SELECT p.key, p.name FROM people p
             WHERE p.organisation_id = $1 AND p.deleted_at IS NULL AND NOT EXISTS
                (SELECT 1 FROM workspace_members m
                 WHERE m.workspace_id = $2 AND m.subject = p.id)
             ORDER BY lower(p.name), p.key",
        )
        .bind(&actor.organisation_id)
        .bind(&workspace.id)
        .fetch_all(&mut *connection)
        .await?
    } else {
        Vec::new()
    };
    Ok(Json(json!({
        "items": items,
        "next_cursor": null,
        "can_manage": can_manage,
        "others": others,
    })))
}

async fn find_person(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<String, ApiError> {
    sqlx::query_scalar(
        "SELECT id FROM people
         WHERE organisation_id = $1 AND key = $2 AND deleted_at IS NULL",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_optional(connection)
    .await?
    .ok_or_else(|| {
        ApiError::not_found(
            format!("There is no person {key:?}"),
            "Look up the key with GET /v1/workspaces/{key}/members",
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewMember {
    #[serde(default)]
    role: Role,
}

async fn set_member(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path((key, person)): Path<(String, String)>,
    Body(new): Body<NewMember>,
) -> Result<StatusCode, ApiError> {
    let (mut transaction, workspace) = begin_running(&pool, &sign_in, &actor, &key).await?;
    let subject = find_person(&mut transaction, &actor.organisation_id, &person).await?;
    sqlx::query(
        "INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (workspace_id, subject) DO UPDATE SET role = excluded.role",
    )
    .bind(&actor.organisation_id)
    .bind(&workspace.id)
    .bind(&subject)
    .bind(match new.role {
        Role::Admin => "admin",
        Role::Member => "member",
    })
    .execute(&mut *transaction)
    .await?;
    let details = json!({ "person": person, "role": new.role });
    audit::record(&mut transaction, &actor, "member.saved", &key, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_member(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path((key, person)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let (mut transaction, workspace) = begin_running(&pool, &sign_in, &actor, &key).await?;
    let subject = find_person(&mut transaction, &actor.organisation_id, &person).await?;
    let removed =
        sqlx::query("DELETE FROM workspace_members WHERE workspace_id = $1 AND subject = $2")
            .bind(&workspace.id)
            .bind(&subject)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
    if removed == 0 {
        return Err(ApiError::not_found(
            format!("{person:?} is not a member of this workspace"),
            "Look up the members with GET /v1/workspaces/{key}/members",
        ));
    }
    let details = json!({ "person": person });
    audit::record(&mut transaction, &actor, "member.removed", &key, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
