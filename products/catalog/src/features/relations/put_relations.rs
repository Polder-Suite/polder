//! Replaces everything that people declared about the relations of an item:
//! `PUT /v1/items/{key}/relations`. What sources saw stays.

use crate::{domain::relation::RelationType, shared::lock_organisation};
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
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Relations {
    relations: Vec<Target>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    #[serde(rename = "type")]
    kind: String,
    item: String,
}

/// What a person declares about an item. `item` is the one on the other side, as it was
/// asked: it is looked up before it is saved.
#[derive(PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct Declared {
    #[serde(rename = "type")]
    kind: RelationType,
    item: String,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<Relations>,
) -> Result<Json<Value>, ApiError> {
    actor.require("services:write")?;
    let mut relations = new
        .relations
        .into_iter()
        .map(|target| {
            Ok(Declared {
                kind: RelationType::parse(&target.kind)?,
                item: target.item,
            })
        })
        .collect::<Result<Vec<_>, Invalid>>()?;
    relations.sort();
    relations.dedup();
    replace(&pool, &actor, &key, &relations).await?;
    Ok(Json(json!({ "relations": relations })))
}

async fn replace(
    pool: &PgPool,
    actor: &Actor,
    key: &str,
    relations: &[Declared],
) -> Result<(), ApiError> {
    if relations.iter().any(|relation| relation.item == key) {
        return Err(ApiError::invalid(
            "An item cannot be related to itself",
            format!("Remove {key} from relations"),
        ));
    }
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let (item, workspace_id) = read(&mut transaction, actor, key)
        .await?
        .ok_or_else(|| unknown(key))?;
    let workspace = actor.changeable_workspace(Some(&workspace_id))?;
    let targets: Vec<&str> = relations
        .iter()
        .map(|relation| relation.item.as_str())
        .collect();
    let missing = missing_items(&mut transaction, organisation, &workspace, &targets).await?;
    if let Some(missing) = missing.first() {
        return Err(ApiError::invalid(
            format!("There is no item {missing}"),
            "Create it first with PUT /v1/items/{key}",
        ));
    }
    let found = relations
        .iter()
        .map(|relation| Ok((relation.kind, Key::parse("item", &relation.item)?)))
        .collect::<Result<Vec<_>, Invalid>>()?;
    replace_declared(&mut transaction, organisation, &workspace, &item, &found).await?;
    let details = json!({ "relations": relations });
    audit::record(&mut transaction, actor, "relations.saved", key, details).await?;
    transaction.commit().await?;
    Ok(())
}

/// The key and workspace of an item that the actor can see.
async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<(Key, String)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT key, workspace_id FROM item_view WHERE organisation_id = $1 AND key = $2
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
async fn replace_declared(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    key: &Key,
    relations: &[(RelationType, Key)],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM relations
         WHERE organisation_id = $1 AND item = $2 AND known_from = 'declared'",
    )
    .bind(organisation_id)
    .bind(key)
    .execute(&mut *connection)
    .await?;
    let kinds: Vec<&str> = relations.iter().map(|(kind, _)| kind.as_str()).collect();
    let targets: Vec<&Key> = relations.iter().map(|(_, target)| target).collect();
    sqlx::query(
        "INSERT INTO relations (organisation_id, item, type, target, known_from, source)
         SELECT $1, $2, type, target, 'declared', ''
         FROM unnest($3::text[], $4::text[]) AS declared (type, target)",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(&kinds)
    .bind(&targets)
    .execute(connection)
    .await?;
    Ok(())
}

fn unknown(key: &str) -> ApiError {
    ApiError::not_found(
        format!("There is no item {key}"),
        "Find it with GET /v1/items, or create it with PUT /v1/items/{key}",
    )
}
