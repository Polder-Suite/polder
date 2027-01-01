//! What can be done with items. The API and the MCP tools both use this.
//!
//! What writes takes a transaction of `begin_change`, which holds the lock of the
//! organisation.

use polder_core::{
    access::ChangeableWorkspace, audit, auth::Actor, domain::Key, error::ApiError, workspaces,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{
    domain::{self, Edge, Fields, ItemKey, Kind, Move, Place, Priority, Search, Title, not_null},
    rank,
    store::{self, Item, Wanted, read},
};
use crate::{
    cycles::{self, CycleId},
    history::{self, Differences, Event},
    projects::{self, Group, ProjectKey},
    shared::{Page, cursor, limit, nullable, page},
};

/// An item with what the caller should know about how it was saved.
#[derive(Serialize)]
pub(super) struct Saved {
    #[serde(flatten)]
    pub item: Item,
    pub warnings: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewItem {
    project: String,
    #[serde(rename = "type")]
    kind: Option<Kind>,
    title: String,
    description: Option<String>,
    priority: Option<Priority>,
    /// The key of a person, or `me`.
    assignee: Option<String>,
    services: Option<Vec<String>>,
    cycle: Option<String>,
    /// The id or name of a status. Left out is the first in the group todo.
    status: Option<String>,
}

/// Only what is sent changes. Null clears.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct Changes {
    #[serde(rename = "type", default, deserialize_with = "nullable")]
    kind: Option<Option<Kind>>,
    #[serde(default, deserialize_with = "nullable")]
    title: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    description: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    priority: Option<Option<Priority>>,
    #[serde(default, deserialize_with = "nullable")]
    assignee: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    services: Option<Option<Vec<String>>>,
    #[serde(default, deserialize_with = "nullable")]
    cycle: Option<Option<String>>,
}

#[derive(Deserialize, Default)]
pub(super) struct Filter {
    /// The key of a workspace.
    workspace: Option<String>,
    project: Option<String>,
    status_group: Option<Group>,
    /// The id or name of a status.
    status: Option<String>,
    /// The key of a person, `me` or `none`.
    assignee: Option<String>,
    #[serde(rename = "type")]
    kind: Option<Kind>,
    priority: Option<Priority>,
    service: Option<String>,
    /// The id of a cycle, or `none`.
    cycle: Option<String>,
    /// Part of the title or key.
    q: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

/// Newest first, in the order they were made. The cursor stays valid when
/// items are changed or deleted.
pub(super) async fn find(
    pool: &PgPool,
    actor: &Actor,
    filter: Filter,
) -> Result<Page<Item>, ApiError> {
    actor.require("items:read")?;
    let assignee = match filter.assignee.as_deref() {
        Some("me") => Some(actor.person()?.to_owned()),
        other => other.map(str::to_owned),
    };
    let q = filter.q.map(|q| Search::parse("q", q)).transpose()?;
    let limit = limit(filter.limit);
    let mut connection = pool.acquire().await?;
    let asked = filter.workspace.as_deref();
    let workspace_id = workspaces::filter(&mut connection, actor, asked).await?;
    let wanted = Wanted {
        workspace_id,
        project: filter.project,
        status_group: filter.status_group,
        status: filter.status,
        assignee,
        kind: filter.kind,
        priority: filter.priority,
        service: filter.service,
        cycle: filter.cycle,
        q,
        before: cursor(filter.cursor.as_deref())?,
    };
    let rows = store::list(&mut connection, actor, &wanted, limit + 1).await?;
    let rows = page(rows, limit, |row| row.seq.to_string());
    Ok(Page {
        items: rows.items.into_iter().map(Item::from).collect(),
        next_cursor: rows.next_cursor,
    })
}

/// Who may change what exists: a person, or an agent acting for one.
pub(super) fn changer(actor: &Actor) -> Result<(), ApiError> {
    actor.require("items:write")?;
    actor.person()?;
    Ok(())
}

/// Keeps the keys that can be keys, and says what looks wrong. Never refuses a
/// service Work does not know: there is no list of services here.
async fn services_of(
    connection: &mut PgConnection,
    actor: &Actor,
    asked: Vec<String>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Key>, ApiError> {
    let services = domain::services(asked, warnings)?;
    for service in store::new_services(connection, actor, &services).await? {
        warnings.push(format!(
            "No other item has the service {service}. Check the spelling."
        ));
    }
    Ok(services)
}

pub(super) async fn create(
    connection: &mut PgConnection,
    actor: &Actor,
    new: NewItem,
) -> Result<Saved, ApiError> {
    actor.require("items:write")?;
    let organisation = &actor.organisation_id;
    let title = Title::parse("title", &new.title)?;
    let description = domain::description(new.description)?;
    let project = projects::open(connection, actor, &new.project).await?;
    let mut warnings = Vec::new();
    if new.kind.is_none() {
        warnings.push("No type given, so it is a task".to_owned());
    }
    if new.priority.is_none() {
        warnings.push("No priority given, so it is medium".to_owned());
    }
    if description.is_none() {
        warnings.push("There is no description".to_owned());
    }
    let assignee = match new.assignee {
        Some(asked) => Some(store::find_person(connection, actor, asked).await?),
        None => None,
    };
    let services = new.services.unwrap_or_default();
    let services = services_of(connection, actor, services, &mut warnings).await?;
    let cycle = match &new.cycle {
        Some(asked) => Some(cycles::open(connection, organisation, &project.key, asked).await?),
        None => None,
    };
    let (status, status_name) = match &new.status {
        Some(asked) => projects::find_status(connection, organisation, &project.key, asked).await?,
        None => projects::first_todo(connection, organisation, &project.key).await?,
    };
    let fields = Fields {
        kind: new.kind.unwrap_or(Kind::Task),
        title,
        description,
        priority: new.priority.unwrap_or(Priority::Medium),
        assignee,
        services,
        cycle,
        status,
        status_name,
    };
    let number = projects::next_number(connection, organisation, &project).await?;
    let rank = store::last_rank(connection, organisation, &project.key, &fields.status).await?;
    let key = ItemKey {
        project: project.key,
        number,
    };
    let workspace = &project.workspace;
    store::insert(connection, actor, workspace, &key, &fields, rank).await?;
    let differences = fields.differences(None);
    history::remember(
        connection,
        actor,
        workspace,
        &key,
        Event::Created,
        differences,
    )
    .await?;
    let key = key.to_string();
    audit::record(connection, actor, "item.created", &key, json!({})).await?;
    let item = read(connection, actor, &key).await?.into();
    Ok(Saved { item, warnings })
}

/// Changes fields, and the status when `status` is given, which puts the item at
/// the end of that column. The caller has checked the version.
pub(super) async fn change(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
    new: Changes,
    status: Option<&str>,
) -> Result<Saved, ApiError> {
    changer(actor)?;
    let organisation = &actor.organisation_id;
    let old = read(connection, actor, key).await?;
    let workspace = actor.changeable_workspace(Some(&old.workspace_id))?;
    let item = old.key();
    let mut after = old.fields.clone();
    let mut rank = old.rank;
    let mut warnings = Vec::new();
    if let Some(kind) = new.kind {
        after.kind = not_null("type", kind)?;
    }
    if let Some(title) = new.title {
        after.title = Title::parse("title", &not_null("title", title)?)?;
    }
    if let Some(description) = new.description {
        after.description = domain::description(description)?;
    }
    if let Some(priority) = new.priority {
        after.priority = not_null("priority", priority)?;
    }
    if let Some(assignee) = new.assignee {
        after.assignee = match assignee {
            Some(asked) => Some(store::find_person(connection, actor, asked).await?),
            None => None,
        };
    }
    if let Some(services) = new.services {
        let services = services.unwrap_or_default();
        after.services = services_of(connection, actor, services, &mut warnings).await?;
    }
    if let Some(cycle) = new.cycle {
        let current = old.fields.cycle.as_ref().map(CycleId::as_str);
        after.cycle = match cycle.as_deref() {
            None => None,
            // It can stay in a cycle that is completed by now.
            asked if asked == current => after.cycle,
            Some(asked) => {
                Some(cycles::open(connection, organisation, &item.project, asked).await?)
            }
        };
    }
    if let Some(asked) = status {
        let (id, name) =
            projects::find_status(connection, organisation, &item.project, asked).await?;
        if id != old.fields.status {
            rank = store::last_rank(connection, organisation, &item.project, &id).await?;
            after.status = id;
            after.status_name = name;
        }
    }
    let differences = after.differences(Some(&old.fields));
    if !differences.is_empty() {
        store::update(connection, organisation, &workspace, &item, &after, rank).await?;
        let fields = json!({ "fields": differences.fields() });
        audit::record(connection, actor, "item.changed", key, fields).await?;
        history::remember(
            connection,
            actor,
            &workspace,
            &item,
            Event::Changed,
            differences,
        )
        .await?;
    }
    let item = read(connection, actor, key).await?.into();
    Ok(Saved { item, warnings })
}

/// Puts a card in an exact place. The caller has checked the version.
pub(super) async fn place(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
    to: &Move,
) -> Result<Item, ApiError> {
    changer(actor)?;
    let organisation = &actor.organisation_id;
    let wanted = to.place()?;
    let old = read(connection, actor, key).await?;
    let workspace = actor.changeable_workspace(Some(&old.workspace_id))?;
    let item = old.key();
    let project = &item.project;
    let (status, status_name) = match &to.status {
        Some(asked) => projects::find_status(connection, organisation, project, asked).await?,
        None => (old.fields.status.clone(), old.fields.status_name.clone()),
    };
    let same_column = status == old.fields.status;
    // Only a status, and it is already there: it stays in its place.
    if same_column && wanted.is_none() {
        return Ok(old.into());
    }
    let before_move = store::ranks(connection, organisation, project, &old.fields.status).await?;
    let old_index = before_move
        .iter()
        .position(|(number, _)| *number == item.number)
        .unwrap_or_default();
    let mut column = if same_column {
        before_move
    } else {
        store::ranks(connection, organisation, project, &status).await?
    };
    column.retain(|(number, _)| *number != item.number);
    let index_of = |anchor: &str| {
        ItemKey::parse(anchor)
            .filter(|anchor| anchor.project == *project)
            .and_then(|anchor| {
                column
                    .iter()
                    .position(|(number, _)| *number == anchor.number)
            })
            .ok_or_else(|| {
                ApiError::conflict(
                    "not_in_that_status",
                    format!("{anchor} is not another item in {status_name} of {project}"),
                    format!(
                        "Read the board again with GET /v1/projects/{project}/board and use a \
                         card of that column, or send position first or last"
                    ),
                )
            })
    };
    let index = match wanted {
        Some(Place::After(anchor)) => index_of(anchor)? + 1,
        Some(Place::Before(anchor)) => index_of(anchor)?,
        Some(Place::At(Edge::First)) => 0,
        Some(Place::At(Edge::Last)) | None => column.len(),
    };
    if same_column && index == old_index {
        return Ok(old.into());
    }
    let previous = index.checked_sub(1).map(|i| column[i].1);
    let following = column.get(index).map(|(_, rank)| *rank);
    let new_rank = match rank::between(previous, following) {
        Some(rank) => rank,
        None => {
            // No room left there, so the whole column is numbered again.
            let mut numbers: Vec<i32> = column.iter().map(|(number, _)| *number).collect();
            numbers.insert(index, item.number);
            let ranks = rank::spread(numbers.len());
            store::renumber(
                connection,
                organisation,
                &workspace,
                &item,
                &numbers,
                &ranks,
            )
            .await?;
            ranks[index]
        }
    };
    store::put_in_place(
        connection,
        organisation,
        &workspace,
        &item,
        &status,
        new_rank,
    )
    .await?;
    let mut differences = Differences::default();
    differences.note("status", json!(old.fields.status_name), json!(status_name));
    differences.add("position", json!(old_index + 1), json!(index + 1));
    history::remember(
        connection,
        actor,
        &workspace,
        &item,
        Event::Moved,
        differences,
    )
    .await?;
    audit::record(
        connection,
        actor,
        "item.moved",
        key,
        json!({ "status": status_name, "position": index + 1 }),
    )
    .await?;
    Ok(read(connection, actor, key).await?.into())
}

/// For an item that was just read.
pub(super) async fn delete(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    key: &ItemKey,
    title: &Title,
) -> Result<(), ApiError> {
    store::delete(connection, &actor.organisation_id, workspace, key).await?;
    let mut differences = Differences::default();
    differences.add("title", json!(title), Value::Null);
    history::remember(
        connection,
        actor,
        workspace,
        key,
        Event::Deleted,
        differences,
    )
    .await?;
    audit::record(
        connection,
        actor,
        "item.deleted",
        &key.to_string(),
        json!({}),
    )
    .await?;
    Ok(())
}

/// Moves what is not done from one cycle to another, or to the backlog.
pub(crate) async fn carry_over(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    project: &ProjectKey,
    from: &CycleId,
    to: Option<&CycleId>,
) -> Result<Vec<ItemKey>, ApiError> {
    let organisation = &actor.organisation_id;
    let mut numbers =
        store::change_cycle(connection, organisation, workspace, project, from, to).await?;
    numbers.sort_unstable();
    let mut moved = Vec::new();
    for number in numbers {
        let item = ItemKey {
            project: project.clone(),
            number,
        };
        let mut differences = Differences::default();
        differences.add("cycle", json!(from), json!(to));
        history::remember(
            connection,
            actor,
            workspace,
            &item,
            Event::Changed,
            differences,
        )
        .await?;
        moved.push(item);
    }
    Ok(moved)
}
