//! The queries on items. What is saved comes from [`super::domain`].

use polder_core::{
    access::ChangeableWorkspace,
    auth::Actor,
    domain::{Key, Name},
};
use sqlx::PgConnection;

use super::domain::{Description, Item, Kind, Lifecycle, Properties, PropertyFilter, SetByHand};

/// What a list is narrowed down to. The text in it is only compared with.
pub struct Wanted {
    /// The id, and only of one that the actor can see.
    pub workspace_id: Option<String>,
    pub kind: Option<Kind>,
    pub owner: Option<String>,
    /// Retired items are left out when it is not given.
    pub lifecycle: Option<Lifecycle>,
    pub property: Option<PropertyFilter>,
    pub q: Option<String>,
    pub cursor: Option<String>,
}

/// By key, and only what the actor can see.
pub async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    wanted: &Wanted,
    limit: i64,
) -> Result<Vec<Item>, sqlx::Error> {
    let property = wanted.property.as_ref();
    sqlx::query_as(
        "SELECT key, workspace, name, description, owner, kind, properties, lifecycle, missing
         FROM item_view
         WHERE organisation_id = $1 AND ($2::text IS NULL OR owner = $2)
           AND ($3::text IS NULL
                OR position(lower($3) IN lower(concat_ws(' ', key, name, description))) > 0)
           AND ($4::text IS NULL OR key > $4)
           AND ($6::text IS NULL OR kind = $6)
           AND CASE WHEN $7::text IS NULL THEN lifecycle <> 'retired' ELSE lifecycle = $7 END
           AND ($8::text IS NULL OR properties ->> $8 = $9)
           AND ($10::text IS NULL OR workspace_id = $10)
           AND ($11::text[] IS NULL OR workspace_id = ANY($11))
         ORDER BY key LIMIT $5",
    )
    .bind(&actor.organisation_id)
    .bind(&wanted.owner)
    .bind(&wanted.q)
    .bind(&wanted.cursor)
    .bind(limit)
    .bind(wanted.kind)
    .bind(wanted.lifecycle)
    .bind(property.map(|property| &property.name))
    .bind(property.map(|property| &property.value))
    .bind(&wanted.workspace_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await
}

/// The item and its version, when there is one that the actor can see.
pub async fn read(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Option<(Item, i32)>, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct Row {
        #[sqlx(flatten)]
        item: Item,
        version: i32,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT * FROM item_view WHERE organisation_id = $1 AND key = $2
           AND ($3::text[] IS NULL OR workspace_id = ANY($3))",
    )
    .bind(&actor.organisation_id)
    .bind(key)
    .bind(actor.readable())
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| (row.item, row.version)))
}

/// The id of its workspace, also of an item that the caller may not see.
pub async fn workspace_of(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT workspace_id FROM items WHERE organisation_id = $1 AND key = $2")
        .bind(organisation_id)
        .bind(key)
        .fetch_optional(connection)
        .await
}

/// What `PUT` stored, so that a form can send it back without fixing what sources
/// say. Empty fields for an item that does not exist.
pub async fn set_by_hand(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<SetByHand, sqlx::Error> {
    #[derive(sqlx::FromRow)]
    struct Row {
        name: Option<Name>,
        description: Option<Description>,
        owner: Option<Key>,
        kind: Option<Kind>,
        properties: Properties,
        lifecycle: Lifecycle,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT name, description, owner, kind, properties, lifecycle FROM items
         WHERE organisation_id = $1 AND key = $2",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_optional(connection)
    .await?;
    Ok(row.map_or_else(SetByHand::default, |row| SetByHand {
        workspace: None,
        name: row.name,
        description: row.description,
        owner: row.owner,
        kind: row.kind,
        properties: row.properties,
        lifecycle: row.lifecycle,
    }))
}

/// Adds the item to this workspace, or changes it and puts it there. Ask for the
/// workspace that it was in too.
pub async fn save(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace: &ChangeableWorkspace,
    key: &Key,
    set: &SetByHand,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO items AS i
            (organisation_id, key, by_hand, name, description, owner, kind, properties, lifecycle,
             workspace_id)
         VALUES ($1, $2, true, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (organisation_id, key) DO UPDATE
         SET by_hand = true, name = excluded.name, description = excluded.description,
             owner = excluded.owner, kind = excluded.kind, properties = excluded.properties,
             lifecycle = excluded.lifecycle, workspace_id = excluded.workspace_id,
             version = i.version + 1",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(&set.name)
    .bind(&set.description)
    .bind(&set.owner)
    .bind(set.kind)
    .bind(&set.properties)
    .bind(set.lifecycle)
    .bind(workspace.id())
    .execute(connection)
    .await?;
    Ok(())
}

/// Deletes an item of this workspace and everything about it.
pub async fn delete(
    connection: &mut PgConnection,
    organisation_id: &str,
    _workspace: &ChangeableWorkspace,
    key: &Key,
) -> Result<(), sqlx::Error> {
    for statement in [
        "DELETE FROM relations WHERE organisation_id = $1 AND (item = $2 OR target = $2)",
        "DELETE FROM item_sources WHERE organisation_id = $1 AND item = $2",
        "DELETE FROM changes WHERE organisation_id = $1 AND service = $2",
        "DELETE FROM items WHERE organisation_id = $1 AND key = $2",
    ] {
        sqlx::query(statement)
            .bind(organisation_id)
            .bind(key)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}

/// One change at a time per organisation, so that a sync and a person cannot collide.
pub async fn lock_organisation(
    connection: &mut PgConnection,
    organisation_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT 1 FROM organisations WHERE id = $1 FOR NO KEY UPDATE")
        .bind(organisation_id)
        .execute(connection)
        .await?;
    Ok(())
}
