//! The queries of a sync. One sync can write in several workspaces, so most of them take
//! [`Checked`] and not one workspace.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use polder_core::{
    access::ChangeableWorkspace,
    auth::Actor,
    domain::{Key, Name},
    error::ApiError,
};
use serde::Serialize;
use sqlx::PgConnection;

use super::domain::{Link, Seen};
use crate::items::{self, Description, Properties};

#[derive(Serialize, sqlx::FromRow)]
pub struct SeenBy {
    pub source: String,
    pub missing: bool,
    seen_at: DateTime<Utc>,
}

/// The sources that know or knew this item, by name.
pub async fn seen_by(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Vec<SeenBy>, sqlx::Error> {
    sqlx::query_as(
        "SELECT source, missing, seen_at FROM item_sources
         WHERE organisation_id = $1 AND item = $2 ORDER BY source",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_all(connection)
    .await
}

/// What a source sent, of which the actor may change every item that exists. Only
/// [`Checked::new`] makes one, so nothing here can write without that check.
pub struct Checked<'a> {
    actor: &'a Actor,
    source: &'a Key,
    items: &'a [Seen],
    keys: Vec<&'a Key>,
}

impl<'a> Checked<'a> {
    /// Refuses a sync that names an item that the sender may not change.
    pub async fn new(
        connection: &mut PgConnection,
        actor: &'a Actor,
        source: &'a Key,
        items: &'a [Seen],
    ) -> Result<Self, ApiError> {
        let checked = Self {
            actor,
            source,
            items,
            keys: items.iter().map(|item| &item.key).collect(),
        };
        if actor.changeable().is_none() {
            return Ok(checked);
        }
        let known: Vec<(String, String)> = sqlx::query_as(
            "SELECT key, workspace_id FROM items WHERE organisation_id = $1 AND key = ANY($2)
             ORDER BY key",
        )
        .bind(&actor.organisation_id)
        .bind(&checked.keys)
        .fetch_all(connection)
        .await?;
        if let Some((key, _)) = known.iter().find(|(_, at)| !actor.may_read(Some(at))) {
            return Err(items::taken(key));
        }
        for (_, at) in &known {
            actor.require_change(Some(at))?;
        }
        Ok(checked)
    }

    /// Those that are not items yet.
    pub async fn new_items(
        &self,
        connection: &mut PgConnection,
    ) -> Result<Vec<&'a Seen>, sqlx::Error> {
        let known: Vec<String> = sqlx::query_scalar(
            "SELECT key FROM items WHERE organisation_id = $1 AND key = ANY($2)",
        )
        .bind(&self.actor.organisation_id)
        .bind(&self.keys)
        .fetch_all(connection)
        .await?;
        let known: HashSet<String> = known.into_iter().collect();
        let new = self.items.iter();
        Ok(new
            .filter(|item| !known.contains(item.key.as_str()))
            .collect())
    }

    /// Adds items that nobody set by hand, each to its workspace.
    pub async fn add_items(
        &self,
        connection: &mut PgConnection,
        new: &[(&Key, ChangeableWorkspace)],
    ) -> Result<(), sqlx::Error> {
        let keys: Vec<&Key> = new.iter().map(|(key, _)| *key).collect();
        let workspaces: Vec<Option<&str>> =
            new.iter().map(|(_, workspace)| workspace.id()).collect();
        sqlx::query(
            "INSERT INTO items (organisation_id, key, by_hand, workspace_id)
             SELECT $1, key, false, workspace_id
             FROM unnest($2::text[], $3::text[]) AS new (key, workspace_id)
             ON CONFLICT (organisation_id, key) DO NOTHING",
        )
        .bind(&self.actor.organisation_id)
        .bind(&keys)
        .bind(&workspaces)
        .execute(connection)
        .await?;
        Ok(())
    }

    /// Marks what the source no longer sees, and returns the keys. Only what the sender
    /// may change.
    pub async fn mark_missing(
        &self,
        connection: &mut PgConnection,
    ) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar(
            "UPDATE item_sources SET missing = true
             WHERE organisation_id = $1 AND source = $2 AND NOT missing AND item <> ALL($3)
               AND ($4::text[] IS NULL OR EXISTS (SELECT 1 FROM items i
                    WHERE i.organisation_id = $1 AND i.key = item_sources.item
                      AND i.workspace_id = ANY($4)))
             RETURNING item",
        )
        .bind(&self.actor.organisation_id)
        .bind(self.source)
        .bind(&self.keys)
        .bind(self.actor.changeable())
        .fetch_all(connection)
        .await
    }

    /// Saves what the source says about each item. Add the new ones first.
    pub async fn save_seen(&self, connection: &mut PgConnection) -> Result<(), sqlx::Error> {
        let items = self.items;
        let names: Vec<Option<&Name>> = items.iter().map(|i| i.name.as_ref()).collect();
        let descriptions: Vec<Option<&Description>> =
            items.iter().map(|i| i.description.as_ref()).collect();
        let owners: Vec<Option<&Key>> = items.iter().map(|i| i.owner.as_ref()).collect();
        let kinds: Vec<Option<&str>> = items.iter().map(|i| i.kind.map(|k| k.as_str())).collect();
        let properties: Vec<&Properties> = items.iter().map(|i| &i.properties).collect();
        sqlx::query(
            "INSERT INTO item_sources
                (organisation_id, source, item, name, description, owner, kind, properties, seen_at)
             SELECT $1, $2, key, name, description, owner, kind, properties, now()
             FROM unnest($3::text[], $4::text[], $5::text[], $6::text[], $7::text[], $8::jsonb[])
                AS seen (key, name, description, owner, kind, properties)
             ON CONFLICT (organisation_id, source, item) DO UPDATE
             SET name = excluded.name, description = excluded.description, owner = excluded.owner,
                 kind = excluded.kind, properties = excluded.properties,
                 seen_at = excluded.seen_at, missing = false",
        )
        .bind(&self.actor.organisation_id)
        .bind(self.source)
        .bind(&self.keys)
        .bind(&names)
        .bind(&descriptions)
        .bind(&owners)
        .bind(&kinds)
        .bind(&properties)
        .execute(connection)
        .await?;
        Ok(())
    }

    /// Replaces the relations that the source saw, and returns the targets that are not
    /// items. Only what the sender may change.
    pub async fn replace_relations(
        &self,
        connection: &mut PgConnection,
        links: &[Link],
    ) -> Result<Vec<String>, sqlx::Error> {
        let from: Vec<&Key> = links.iter().map(|link| &link.item).collect();
        let types: Vec<&str> = links.iter().map(|link| link.kind.as_str()).collect();
        let to: Vec<&str> = links.iter().map(|link| link.target.as_str()).collect();
        sqlx::query(
            "DELETE FROM relations r WHERE organisation_id = $1 AND source = $2
               AND ($3::text[] IS NULL OR EXISTS (SELECT 1 FROM items i WHERE i.organisation_id = $1
                    AND i.key = r.item AND i.workspace_id = ANY($3)))",
        )
        .bind(&self.actor.organisation_id)
        .bind(self.source)
        .bind(self.actor.changeable())
        .execute(&mut *connection)
        .await?;
        sqlx::query(
            "INSERT INTO relations (organisation_id, item, type, target, known_from, source)
             SELECT DISTINCT $1, seen.item, seen.type, seen.target,
                 CASE seen.type WHEN 'needs' THEN 'traffic' ELSE 'found' END, $2
             FROM unnest($3::text[], $4::text[], $5::text[]) AS seen (item, type, target)
             JOIN items i ON i.organisation_id = $1 AND i.key = seen.item
             JOIN items t ON t.organisation_id = $1 AND t.key = seen.target
                 AND t.workspace_id = i.workspace_id",
        )
        .bind(&self.actor.organisation_id)
        .bind(self.source)
        .bind(&from)
        .bind(&types)
        .bind(&to)
        .execute(&mut *connection)
        .await?;
        // A target that is not an item of the same workspace is like one that does not exist.
        sqlx::query_scalar(
            "SELECT DISTINCT seen.target FROM unnest($2::text[], $3::text[]) AS seen (item, target)
             WHERE NOT EXISTS (SELECT 1 FROM items i JOIN items t
                 ON t.organisation_id = i.organisation_id AND t.workspace_id = i.workspace_id
                 WHERE i.organisation_id = $1 AND i.key = seen.item AND t.key = seen.target)
             ORDER BY seen.target",
        )
        .bind(&self.actor.organisation_id)
        .bind(&from)
        .bind(&to)
        .fetch_all(connection)
        .await
    }
}
