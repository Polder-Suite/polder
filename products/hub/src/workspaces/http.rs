//! The routes for workspaces and their members.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
};
use polder_core::{
    audit, auth::Actor, domain::Key, error::ApiError, http::Body, sign_in::SignIn,
    workspaces::Workspace,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{domain::Details, manage, store};
use crate::roles::Role;

/// In one organisation, with the archived ones. Every product copies all workspaces of all
/// organisations, so one organisation must not be able to make that too much.
const MOST_WORKSPACES: i64 = 500;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewWorkspace {
    name: String,
    private: Option<bool>,
}

/// Makes a workspace, or changes one. The key never changes.
pub(super) async fn save(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewWorkspace>,
) -> Result<Json<Value>, ApiError> {
    let key = Key::parse("workspace", &key)?;
    let details = Details::parse(&new.name, new.private)?;
    let (mut transaction, workspace) = manage::begin_saving(&pool, &sign_in, &actor, &key).await?;
    if store::is_one_too_many(&mut transaction, &workspace, MOST_WORKSPACES).await? {
        return Err(ApiError::conflict(
            "too_many_workspaces",
            format!("An organisation has at most {MOST_WORKSPACES} workspaces"),
            "Use one that is there, or restore an archived one",
        ));
    }
    if store::save(&mut transaction, &workspace, &details).await? {
        // Whoever makes a workspace is its admin.
        store::add_first_admin(&mut transaction, &workspace, actor.person()?).await?;
    }
    audit::record(
        &mut transaction,
        &actor,
        "workspace.saved",
        key.as_str(),
        json!(details),
    )
    .await?;
    let saved = store::read_saved(&mut transaction, &workspace).await?;
    transaction.commit().await?;
    Ok(Json(json!(saved)))
}

pub(super) async fn archive(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Workspace>, ApiError> {
    set_archived(&pool, &sign_in, &actor, &key, true).await
}

pub(super) async fn restore(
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
    let (mut transaction, managed) =
        manage::begin_as_organisation_admin(pool, sign_in, actor, key).await?;
    let organisation_id = &actor.organisation_id;
    let found = managed.workspace();
    if found.archived == archived {
        return Ok(Json(found.clone()));
    }
    if archived && !store::has_other_open(&mut transaction, organisation_id, &found.id).await? {
        return Err(ApiError::conflict(
            "last_workspace",
            "This is the only workspace that is not archived",
            "Make or restore another one first",
        ));
    }
    store::set_archived(&mut transaction, organisation_id, &managed, archived).await?;
    let action = if archived {
        "workspace.archived"
    } else {
        "workspace.restored"
    };
    audit::record(&mut transaction, actor, action, key, json!({})).await?;
    let saved = manage::find(&mut transaction, actor, key).await?;
    transaction.commit().await?;
    Ok(Json(saved))
}

/// Who is in a workspace. Whoever may manage it also gets who could be added.
pub(super) async fn members(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<Json<Value>, ApiError> {
    actor.person()?;
    let mut connection = pool.acquire().await?;
    let workspace = manage::find(&mut connection, &actor, &key).await?;
    let items = store::members(&mut connection, &workspace.id).await?;
    let can_manage = manage::may_manage(&mut connection, &actor, &workspace).await?;
    let others = if can_manage {
        store::others(&mut connection, &actor.organisation_id, &workspace.id).await?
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
    actor: &Actor,
    key: &str,
) -> Result<String, ApiError> {
    store::find_person(connection, &actor.organisation_id, key)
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
pub(super) struct NewMember {
    #[serde(default)]
    role: Role,
}

pub(super) async fn set_member(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path((key, person)): Path<(String, String)>,
    Body(new): Body<NewMember>,
) -> Result<StatusCode, ApiError> {
    let (mut transaction, managed) = manage::begin(&pool, &sign_in, &actor, &key).await?;
    let person_id = find_person(&mut transaction, &actor, &person).await?;
    store::save_member(
        &mut transaction,
        &actor.organisation_id,
        &managed,
        &person_id,
        new.role,
    )
    .await?;
    let details = json!({ "person": person, "role": new.role });
    audit::record(&mut transaction, &actor, "member.saved", &key, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn remove_member(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path((key, person)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let (mut transaction, managed) = manage::begin(&pool, &sign_in, &actor, &key).await?;
    let person_id = find_person(&mut transaction, &actor, &person).await?;
    if !store::remove_member(&mut transaction, &managed, &person_id).await? {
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
