//! The queries on relations.

use polder_core::{access::ChangeableWorkspace, domain::Key};
use serde::Serialize;
use sqlx::PgConnection;

use super::domain::{KnownFrom, Relation, RelationType};
use crate::items::Kind;

/// A relation as one of its two items sees it.
#[derive(Serialize, sqlx::FromRow)]
pub struct Related {
    #[serde(rename = "type")]
    #[sqlx(rename = "type")]
    kind: RelationType,
    /// The item on the other side.
    item: String,
    known_from: KnownFrom,
    /// The source that saw it. Empty when a person declared it.
    source: Option<String>,
}

/// From this item to others.
pub async fn outgoing(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<Related>, sqlx::Error> {
    sqlx::query_as(
        "SELECT type, target AS item, known_from, nullif(source, '') AS source FROM relations
         WHERE organisation_id = $1 AND relations.item = $2
         ORDER BY type, target, relations.source",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// From others to this item.
pub async fn incoming(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<Related>, sqlx::Error> {
    sqlx::query_as(
        "SELECT type, item, known_from, nullif(source, '') AS source FROM relations
         WHERE organisation_id = $1 AND target = $2
         ORDER BY type, relations.item, relations.source",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// The keys of what people said that this item needs.
pub async fn declared_needs(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT target FROM relations
         WHERE organisation_id = $1 AND item = $2 AND type = 'needs' AND known_from = 'declared'
         ORDER BY target",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// Those of `keys` that are no item of this workspace, sorted. An item of another
/// workspace is like one that does not exist.
pub async fn missing_items(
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

/// Replaces what people declared for an item of this workspace, of one type when `only`
/// is given. What sources saw stays. Ask [`missing_items`] about the targets first.
pub async fn replace_declared(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    key: &Key,
    only: Option<RelationType>,
    relations: &[(RelationType, Key)],
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM relations
         WHERE organisation_id = $1 AND item = $2 AND known_from = 'declared'
           AND ($3::text IS NULL OR type = $3)",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(only)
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

/// For an item that was moved to this workspace: removes its relations with what stays
/// behind in another one.
pub async fn leave_behind(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace: &ChangeableWorkspace,
    key: &Key,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM relations r WHERE organisation_id = $1 AND (item = $2 OR target = $2)
           AND EXISTS (SELECT 1 FROM items i WHERE i.organisation_id = $1
                AND i.key IN (r.item, r.target) AND i.workspace_id <> $3)",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(workspace.id())
    .execute(connection)
    .await?;
    Ok(())
}

/// Every relation in the workspace of this item. Nothing relates two workspaces, so
/// these are enough to walk from it.
pub async fn around(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<Relation>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.item, r.target, r.type, r.known_from FROM relations r
         JOIN items i ON i.organisation_id = r.organisation_id AND i.key = r.item
         WHERE r.organisation_id = $1 AND i.workspace_id =
            (SELECT workspace_id FROM items WHERE organisation_id = $1 AND key = $2)",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// The keys of the retired items.
pub async fn retired(
    connection: &mut PgConnection,
    organisation_id: &str,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT key FROM items WHERE organisation_id = $1 AND lifecycle = 'retired'")
        .bind(organisation_id)
        .fetch_all(connection)
        .await
}

/// What is shown of an item that is reached.
#[derive(sqlx::FromRow)]
pub struct Known {
    pub key: String,
    pub kind: Kind,
    pub owner: Option<String>,
    /// The key of its workspace.
    pub workspace: String,
}

/// Only for keys that were reached from an item that the actor can see.
pub async fn known(
    connection: &mut PgConnection,
    organisation_id: &str,
    keys: &[&str],
) -> Result<Vec<Known>, sqlx::Error> {
    sqlx::query_as(
        "SELECT key, kind, owner, workspace FROM item_view
         WHERE organisation_id = $1 AND key = ANY($2)",
    )
    .bind(organisation_id)
    .bind(keys)
    .fetch_all(connection)
    .await
}
