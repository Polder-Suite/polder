//! The route for a sync, and what `/v1/services` does in the same way.

use std::collections::HashMap;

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

use super::{
    domain::{Link, Seen, in_order},
    store::Checked,
};
use crate::{
    items::{Description, Kind, MAX_DESCRIPTION, Properties, lock_organisation},
    relations::Target,
    teams,
};

#[derive(Deserialize)]
pub struct Sync {
    /// For new items. An item can name its own.
    workspace: Option<String>,
    items: Vec<Synced>,
}

/// One item as a source sends it. Unknown fields are ignored, because machines
/// often send more.
#[derive(Deserialize)]
pub struct Synced {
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
            let (kind, target) = target.parse().map_err(about)?;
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

pub struct SyncResult {
    pub synced: usize,
    pub missing: Vec<String>,
    pub unknown_teams: Vec<String>,
    /// Targets of relations that are not items.
    pub unknown_items: Vec<String>,
}

pub async fn put(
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
pub async fn sync(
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
    let unknown_teams = teams::unknown(&mut transaction, organisation, &owners).await?;
    for item in &mut items {
        item.set_owner(&unknown_teams)?;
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
        unknown_teams,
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
