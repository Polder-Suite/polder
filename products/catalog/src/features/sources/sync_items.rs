//! A sync of one source: `PUT /v1/sources/{name}/items`.
//!
//! The sync of services is this one with every item a service, so it calls [`sync`].
//! One sync can write in several workspaces, so most queries take [`Checked`] and not one
//! workspace.

use std::collections::{HashMap, HashSet};

use crate::{
    domain::{
        item::{Description, Kind, MAX_DESCRIPTION, Properties},
        relation::RelationType,
        sync::{Link, Seen, in_order},
    },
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
    domain::{Invalid, Key, Name},
    error::ApiError,
    http::Body,
    workspaces,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sqlx::{PgConnection, PgPool};

#[derive(Deserialize)]
pub(super) struct Sync {
    /// For new items. An item can name its own.
    workspace: Option<String>,
    items: Vec<Synced>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Target {
    #[serde(rename = "type")]
    pub kind: String,
    pub item: String,
}

/// One item as a source sends it. Unknown fields are ignored, because machines
/// often send more.
#[derive(Deserialize)]
pub(crate) struct Synced {
    pub key: String,
    /// Only used when the item is new.
    pub workspace: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub owner: Option<String>,
    pub kind: Option<String>,
    pub properties: Option<Map<String, Value>>,
    #[serde(default)]
    pub relations: Vec<Target>,
}

impl Synced {
    /// Adds the relations to `links`, without those of an item with itself.
    fn parse(self, what: &str, links: &mut Vec<Link>) -> Result<Seen, Invalid> {
        let key = Key::parse(what, &self.key)?;
        let about = |error: Invalid| Invalid::new(format!("{key}: {}", error.title), error.fix);
        let kind = self.kind.as_deref().map(Kind::parse);
        let kind = kind.transpose().map_err(about)?;
        let properties = self.properties.unwrap_or_default();
        let properties = Properties::parse(properties).map_err(about)?;
        for target in self.relations {
            let kind = RelationType::parse(&target.kind).map_err(about)?;
            let target = target.item;
            if target != self.key {
                links.push(Link {
                    item: key.clone(),
                    kind,
                    target,
                });
            }
        }
        // Nobody typed these here, so one that is too long is cut and does not stop the sync.
        let name = self.name.filter(|name| !name.trim().is_empty());
        let name = name.map(|name| Name::shortened(&name, &key));
        let description = self.description.map(short_description);
        let description = description.transpose().map_err(about)?;
        Ok(Seen {
            key,
            workspace: self.workspace,
            name,
            description,
            asked_owner: self.owner,
            owner: None,
            kind,
            properties,
        })
    }
}

fn short_description(text: String) -> Result<Description, Invalid> {
    let short: String = text.chars().take(MAX_DESCRIPTION).collect();
    Description::parse("description", short)
}

pub(crate) struct SyncResult {
    pub synced: usize,
    pub missing: Vec<String>,
    pub unknown_teams: Vec<String>,
    /// Targets of relations that are not items.
    pub unknown_items: Vec<String>,
}

pub(super) async fn handle(
    State(pool): State<PgPool>,
    actor: Actor,
    Path(source): Path<String>,
    Body(Sync { workspace, items }): Body<Sync>,
) -> Result<Json<Value>, ApiError> {
    let answer = |result: SyncResult| {
        json!({
            "synced": result.synced,
            "missing": result.missing,
            "unknown_teams": result.unknown_teams,
            "unknown_items": result.unknown_items,
        })
    };
    sync(&pool, &actor, &source, "item", workspace, items, answer)
        .await
        .map(Json)
}

/// Replaces everything one source knows. Leaves out teams and items that do not
/// exist and reports them, so one mistake cannot stop a sync. `answer` turns the
/// result into what the caller and the audit log get.
pub(crate) async fn sync(
    pool: &PgPool,
    actor: &Actor,
    source: &str,
    what: &str,
    workspace: Option<String>,
    items: Vec<Synced>,
    answer: impl FnOnce(SyncResult) -> Value,
) -> Result<Value, ApiError> {
    actor.require("sources:write")?;
    let source = Key::parse("source", source)?;
    let mut links = Vec::new();
    let items = items
        .into_iter()
        .map(|item| item.parse(what, &mut links))
        .collect::<Result<Vec<_>, Invalid>>()?;
    let mut items = in_order(what, items)?;

    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    let owners: Vec<&str> = items
        .iter()
        .filter_map(|item| item.asked_owner.as_deref())
        .collect();
    let unknown_owners = unknown_teams(&mut transaction, organisation, &owners).await?;
    for item in &mut items {
        item.set_owner(&unknown_owners)?;
    }
    let checked = Checked::new(&mut transaction, actor, &source, &items).await?;
    let new = checked.new_items(&mut transaction).await?;
    let new = place(&mut transaction, actor, workspace.as_deref(), &new).await?;
    checked.add_items(&mut transaction, &new).await?;
    let missing = checked.mark_missing(&mut transaction).await?;
    checked.save_seen(&mut transaction).await?;
    let unknown_items = checked.replace_relations(&mut transaction, &links).await?;
    let result = answer(SyncResult {
        synced: items.len(),
        missing,
        unknown_teams: unknown_owners,
        unknown_items,
    });
    audit::record(
        &mut transaction,
        actor,
        "source.synced",
        source.as_str(),
        result.clone(),
    )
    .await?;
    transaction.commit().await?;
    Ok(result)
}

/// The workspace of each new item. Where an item is already stays, whatever a source
/// says.
async fn place<'a>(
    connection: &mut PgConnection,
    actor: &Actor,
    of_sync: Option<&'a str>,
    new: &[&'a Seen],
) -> Result<Vec<(&'a Key, ChangeableWorkspace)>, ApiError> {
    let mut found: HashMap<Option<&str>, ChangeableWorkspace> = HashMap::new();
    let mut placed = Vec::new();
    for item in new {
        let asked = item.workspace.as_deref().or(of_sync);
        let workspace = match found.get(&asked) {
            Some(workspace) => workspace.clone(),
            None => {
                let workspace = workspaces::for_new(connection, actor, asked)
                    .await
                    .map_err(|error| ApiError {
                        title: format!("{}: {}", item.key, error.title),
                        ..error
                    })?;
                let workspace = actor.changeable_workspace(Some(&workspace.id))?;
                found.insert(asked, workspace.clone());
                workspace
            }
        };
        placed.push((&item.key, workspace));
    }
    Ok(placed)
}

/// What a source sent, of which the actor may change every item that exists. Only
/// [`Checked::new`] makes one, so nothing here can write without that check.
struct Checked<'a> {
    actor: &'a Actor,
    source: &'a Key,
    items: &'a [Seen],
    keys: Vec<&'a Key>,
}

impl<'a> Checked<'a> {
    /// Refuses a sync that names an item that the sender may not change.
    async fn new(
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
            return Err(taken(key));
        }
        for (_, at) in &known {
            actor.require_change(Some(at))?;
        }
        Ok(checked)
    }

    /// Those that are not items yet.
    async fn new_items(&self, connection: &mut PgConnection) -> Result<Vec<&'a Seen>, sqlx::Error> {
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
    async fn add_items(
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
    async fn mark_missing(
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
    async fn save_seen(&self, connection: &mut PgConnection) -> Result<(), sqlx::Error> {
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
    async fn replace_relations(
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

/// Those of `keys` that are no team, sorted.
async fn unknown_teams(
    connection: &mut PgConnection,
    organisation_id: &str,
    keys: &[&str],
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT DISTINCT asked FROM unnest($2::text[]) AS asked
         WHERE NOT EXISTS (SELECT 1 FROM teams WHERE organisation_id = $1 AND key = asked)
         ORDER BY asked",
    )
    .bind(organisation_id)
    .bind(keys)
    .fetch_all(connection)
    .await
}

fn taken(key: &str) -> ApiError {
    ApiError::conflict(
        "key_taken",
        format!("The key {key} is taken"),
        "Choose another key",
    )
}
