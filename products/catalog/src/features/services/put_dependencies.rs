//! Replaces what people declared that a service needs:
//! `PUT /v1/services/{key}/dependencies`. Other relations and what sources saw stay.

use crate::{
    domain::item::{Kind, check_kind},
    shared::lock_organisation,
};
use axum::{
    Json,
    extract::{Path, State},
};
use polder_core::{
    access::ChangeableWorkspace,
    audit,
    auth::Actor,
    domain::{Invalid, Key},
    error::ApiError,
    http::Body,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Needs {
    depends_on: Vec<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(mut new): Body<Needs>,
) -> Result<Json<Needs>, ApiError> {
    new.depends_on.sort();
    new.depends_on.dedup();
    replace(&pool, &actor, &key, &new.depends_on).await?;
    Ok(Json(new))
}

async fn replace(
    pool: &PgPool,
    actor: &Actor,
    service: &str,
    needs: &[String],
) -> Result<(), ApiError> {
    actor.require("services:write")?;
    if needs.iter().any(|need| need == service) {
        return Err(ApiError::invalid(
            "A service cannot depend on itself",
            format!("Remove {service} from depends_on"),
        ));
    }
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let (key, kind, workspace_id) = read(&mut transaction, actor, service)
        .await?
        .ok_or_else(|| unknown(service))?;
    check_kind(&key, kind, Kind::Service)?;
    let workspace = actor.changeable_workspace(Some(&workspace_id))?;
    let targets: Vec<&str> = needs.iter().map(String::as_str).collect();
    let missing = missing_items(&mut transaction, organisation, &workspace, &targets).await?;
    if let Some(missing) = missing.first() {
        return Err(ApiError::invalid(
            format!("There is no service {missing}"),
            "Create it first with PUT /v1/services/{key}",
        ));
    }
    let found = needs
        .iter()
        .map(|need| Key::parse("service", need))
        .collect::<Result<Vec<_>, Invalid>>()?;
    replace_needs(&mut transaction, organisation, &workspace, &key, &found).await?;
    let details = json!({ "depends_on": targets });
    audit::record(
        &mut transaction,
        actor,
        "dependencies.saved",
        service,
        details,
    )
    .await?;
    transaction.commit().await?;
    Ok(())
}

/// The key, kind and workspace of an item that the actor can see.
async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<(Key, Kind, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT key, kind, workspace_id FROM item_view WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await
}

/// Those of `keys` that are no item of this workspace, sorted. An item of another
/// workspace is like one that does not exist.
async fn missing_items(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace: &ChangeableWorkspace,
    keys: &[&str],
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT asked FROM unnest($2::text[]) AS asked
         WHERE NOT EXISTS (SELECT 1 FROM items WHERE organisation_id = $1 AND key = asked
             AND workspace_id = $3)
         ORDER BY asked",
    )
    .bind(organisation_id)
    .bind(keys)
    .bind(workspace.id())
    .fetch_all(connection)
    .await
}

/// Ask [`missing_items`] about the targets first.
async fn replace_needs(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    key: &Key,
    needs: &[Key],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM relations
         WHERE organisation_id = $1 AND item = $2 AND known_from = 'declared' AND type = 'needs'",
    )
    .bind(organisation_id)
    .bind(key)
    .execute(&mut *connection)
    .await?;
    sqlx::query(
        "INSERT INTO relations (organisation_id, item, type, target, known_from, source)
         SELECT $1, $2, 'needs', target, 'declared', '' FROM unnest($3::text[]) AS need (target)",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(needs)
    .execute(connection)
    .await?;
    Ok(())
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no service {key}"),
        "Find it with GET /v1/services, or create it with PUT /v1/services/{key}",
    )
}
