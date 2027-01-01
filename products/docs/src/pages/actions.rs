//! What can be done with a page, with the checks. The API and the tools use the same
//! functions, and so do revisions and suggestions.

use polder_core::{
    access::ChangeableWorkspace,
    auth::{Actor, ActorKind},
    error::ApiError,
    id, workspaces,
};
use sqlx::{PgConnection, PgPool};

use super::{
    domain::Place,
    http::NewPage,
    store::{self, Page, Summary},
    tree::{self, MAX_DEPTH, Refusal},
};
use crate::{
    collections,
    revisions::{self, Action},
    search,
    settings::agents_edit_directly,
    shared::{Note, lock_organisation, not_null},
};

pub(crate) fn check_not_archived(page: &Page) -> Result<(), ApiError> {
    if page.summary.archived_at.is_none() {
        return Ok(());
    }
    let id = &page.summary.id;
    Err(ApiError::conflict(
        "page_archived",
        format!("The page {id} is archived"),
        format!("Bring it back first with POST /v1/pages/{id}/unarchive"),
    ))
}

/// Who may change this page: a person, or an agent acting for one where the
/// workspace allows that. Returns the workspace of the page.
pub(crate) async fn check_editor(
    connection: &mut PgConnection,
    actor: &Actor,
    page: &Page,
) -> Result<ChangeableWorkspace, ApiError> {
    actor.require("pages:write")?;
    actor.person()?;
    let Summary {
        id,
        workspace,
        workspace_id,
        ..
    } = &page.summary;
    let changeable = actor.changeable_workspace(Some(workspace_id))?;
    if actor.kind != ActorKind::Agent
        || agents_edit_directly(connection, &actor.organisation_id, workspace_id).await?
    {
        return Ok(changeable);
    }
    Err(ApiError::forbidden(
        "agent_must_suggest",
        format!("An agent cannot change an existing page in the workspace {workspace}"),
        format!(
            "Propose the change with POST /v1/pages/{id}/suggestions or the tool suggest_edit. \
             A person accepts it."
        ),
    ))
}

/// Checks that a page can go under a parent in a collection. A new page is `None`.
pub(super) async fn check_parent(
    connection: &mut PgConnection,
    organisation_id: &str,
    collection_id: &str,
    page: Option<&str>,
    parent: &str,
) -> Result<(), ApiError> {
    let parents = store::parents(connection, organisation_id, collection_id, page).await?;
    // A page that comes from elsewhere does not make a page there a parent.
    let there =
        if store::is_in_collection(connection, organisation_id, collection_id, parent).await? {
            Ok(())
        } else {
            Err(Refusal::UnknownParent)
        };
    let checked = tree::check_parent(&parents, page, parent).and(there);
    checked.map_err(|refusal| match refusal {
        Refusal::UnknownParent => unknown_parent(parent),
        Refusal::Cycle => ApiError::conflict(
            "page_under_itself",
            format!("{parent} is this page, or is somewhere under it"),
            "Choose a parent outside of this page, or move that one away first",
        ),
        Refusal::TooDeep => ApiError::conflict(
            "tree_too_deep",
            format!("That goes more than {MAX_DEPTH} pages deep"),
            "Choose a parent that is higher in the tree",
        ),
    })
}

fn unknown_parent(parent: &str) -> ApiError {
    ApiError::invalid(
        format!("The collection has no page {parent} to put this under"),
        "Use a page from GET /v1/tree. A parent is in the same collection and is not archived.",
    )
}

/// The workspace and the id of the collection of a new page: those of its parent, or
/// else the ones for something new. The caller holds the lock of the organisation.
async fn place_of_new(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: Option<&str>,
    collection: Option<&str>,
    parent: Option<&str>,
) -> Result<(ChangeableWorkspace, String), ApiError> {
    let organisation_id = &actor.organisation_id;
    let named = match collection {
        Some(id) => Some(collections::find(connection, actor, id).await?),
        None => None,
    };
    let (workspace_id, collection_id) = if let Some(parent) = parent {
        let (workspace_id, collection_id) = store::place_of(connection, organisation_id, parent)
            .await?
            .filter(|(workspace_id, _)| actor.may_read(Some(workspace_id)))
            .ok_or_else(|| unknown_parent(parent))?;
        if let Some(asked) = workspace
            && workspaces::find(connection, actor, asked).await?.id != workspace_id
        {
            return Err(ApiError::invalid(
                format!("The page {parent} is not in the workspace {asked}"),
                "Leave out workspace, or choose a parent in that workspace",
            ));
        }
        if named.is_some_and(|named| named.id != collection_id) {
            return Err(ApiError::invalid(
                format!("The page {parent} is not in that collection"),
                "Leave out collection, or choose a parent in that collection",
            ));
        }
        (workspace_id, Some(collection_id))
    } else if let Some(named) = named {
        if let Some(asked) = workspace
            && workspaces::find(connection, actor, asked).await?.id != named.workspace_id
        {
            return Err(not_in_workspace(asked));
        }
        (named.workspace_id, Some(named.id))
    } else {
        let workspace = workspaces::for_new(connection, actor, workspace).await?;
        (workspace.id, None)
    };
    let changeable = actor.changeable_workspace(Some(&workspace_id))?;
    workspaces::check_open_id(connection, organisation_id, &workspace_id).await?;
    let collection_id = match collection_id {
        Some(id) => id,
        None => collections::only(connection, actor, &changeable).await?,
    };
    Ok((changeable, collection_id))
}

fn not_in_workspace(asked: &str) -> ApiError {
    ApiError::invalid(
        format!("That collection is not in the workspace {asked}"),
        "Leave out workspace, or choose a collection in that workspace",
    )
}

pub(super) async fn create(pool: &PgPool, actor: &Actor, new: NewPage) -> Result<Page, ApiError> {
    let organisation = &actor.organisation_id;
    let mut transaction = pool.begin().await?;
    lock_organisation(&mut transaction, organisation).await?;
    actor.require("pages:write")?;
    let (draft, asked) = new.checked()?;
    let parent = asked.parent.as_deref();
    let (workspace, collection) = place_of_new(
        &mut transaction,
        actor,
        asked.workspace.as_deref(),
        asked.collection.as_deref(),
        parent,
    )
    .await?;
    if let Some(parent) = parent {
        check_parent(&mut transaction, organisation, &collection, None, parent).await?;
    }
    let id = id::new("pag");
    let siblings = store::siblings(&mut transaction, organisation, &collection, parent).await?;
    let (order, position) = tree::place(siblings, &id, asked.position.map(|p| p as usize));
    let place = Place {
        collection,
        parent: asked.parent,
        position,
    };
    let page = store::insert(&mut transaction, actor, &workspace, &id, &draft, &place).await?;
    store::number(&mut transaction, organisation, &workspace, &order).await?;
    index(&mut transaction, actor, &workspace, &page).await?;
    let note = draft.note.as_ref();
    let action = Action::Created;
    revisions::remember(
        &mut transaction,
        actor,
        &workspace,
        &page,
        action,
        note,
        &[],
    )
    .await?;
    transaction.commit().await?;
    Ok(page)
}

async fn index(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    page: &Page,
) -> Result<(), sqlx::Error> {
    let Summary { id, title, .. } = &page.summary;
    let (organisation, title, body) = (&actor.organisation_id, title.as_str(), page.body.as_str());
    search::index(connection, organisation, workspace, id, title, body).await
}

/// Saves what differs from `old` as one new revision, in this workspace. Without a
/// difference there is none. The caller holds the lock of the organisation, has checked
/// who may do this, and has made room at the new place.
pub(crate) async fn save(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &ChangeableWorkspace,
    old: &Page,
    new: Page,
    action: Action<'_>,
    note: Option<&Note>,
) -> Result<Page, ApiError> {
    let (was, is) = (&old.summary, &new.summary);
    let changed: Vec<&str> = [
        (
            "workspace",
            Some(was.workspace_id.as_str()) != workspace.id(),
        ),
        ("collection", was.collection != is.collection),
        ("title", was.title != is.title),
        ("emoji", was.emoji != is.emoji),
        ("body", old.body != new.body),
        ("parent", was.parent != is.parent),
        ("position", was.position != is.position),
        ("kind", was.kind != is.kind),
        ("services", was.services != is.services),
        ("archived_at", was.archived_at != is.archived_at),
    ]
    .into_iter()
    .filter_map(|(name, differs)| differs.then_some(name))
    .collect();
    if changed.is_empty() {
        return Ok(new);
    }
    let page = store::update(connection, actor, workspace, &new).await?;
    if changed.contains(&"title") || changed.contains(&"body") {
        index(connection, actor, workspace, &page).await?;
    }
    revisions::remember(connection, actor, workspace, &page, action, note, &changed).await?;
    Ok(page)
}

/// Closes the gap that a page leaves behind in its workspace.
pub(super) async fn leave(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace: &ChangeableWorkspace,
    page: &Summary,
) -> Result<(), sqlx::Error> {
    let parent = page.parent.as_deref();
    let mut order = store::siblings(connection, organisation_id, &page.collection, parent).await?;
    order.retain(|id| *id != page.id);
    store::number(connection, organisation_id, workspace, &order).await
}

/// Where a change puts a page. Often that is where it is.
pub(super) struct Destination {
    pub workspace: ChangeableWorkspace,
    /// The id of a collection.
    pub collection: String,
}

/// `from` is the workspace of the page. `workspace` and `collection` are what was asked,
/// where null is refused.
pub(super) async fn destination(
    connection: &mut PgConnection,
    actor: &Actor,
    page: &Summary,
    from: &ChangeableWorkspace,
    workspace: Option<Option<String>>,
    collection: Option<Option<String>>,
) -> Result<Destination, ApiError> {
    let asked = workspace
        .map(|asked| not_null("workspace", asked))
        .transpose()?;
    let named = match collection {
        Some(id) => {
            let id = not_null("collection", id)?;
            Some(collections::find(connection, actor, &id).await?)
        }
        None => None,
    };
    // A collection says which workspace it is in.
    let asked = match (asked, &named) {
        (Some(asked), Some(named)) if asked != named.workspace => {
            return Err(not_in_workspace(&asked));
        }
        (asked, named) => named.as_ref().map(|one| one.workspace.clone()).or(asked),
    };
    let moved = match asked {
        Some(asked) => workspaces::move_to(connection, actor, &page.workspace_id, &asked).await?,
        None => None,
    };
    let to = match &moved {
        Some(moved) => actor.changeable_workspace(Some(&moved.id))?,
        None => from.clone(),
    };
    let collection = match named {
        Some(named) => named.id,
        None if moved.is_some() => {
            collections::counterpart(connection, actor, &page.collection, &to).await?
        }
        None => page.collection.clone(),
    };
    Ok(Destination {
        workspace: to,
        collection,
    })
}

/// Gives `new` its place at the destination, makes room there and closes the gap that it
/// leaves. `parent` and `position` are what was asked. The caller saves the page.
pub(super) async fn put(
    connection: &mut PgConnection,
    organisation: &str,
    from: &ChangeableWorkspace,
    to: &Destination,
    new: &mut Page,
    parent: Option<Option<String>>,
    position: Option<usize>,
) -> Result<(), ApiError> {
    let old = new.summary.clone();
    let elsewhere = to.collection != old.collection;
    // In another collection the old parent is not there, so the page goes to the top.
    let kept = if elsewhere { None } else { old.parent.clone() };
    let parent = parent.unwrap_or(kept);
    let moves = elsewhere || parent != old.parent;
    if moves {
        if let Some(parent) = &parent {
            let page = Some(old.id.as_str());
            check_parent(connection, organisation, &to.collection, page, parent).await?;
        }
        leave(connection, organisation, from, &old).await?;
    }
    if moves || position.is_some() {
        let siblings =
            store::siblings(connection, organisation, &to.collection, parent.as_deref()).await?;
        let (order, position) = tree::place(siblings, &old.id, position);
        store::number(connection, organisation, &to.workspace, &order).await?;
        new.summary.parent = parent;
        new.summary.position = position as i32;
        new.summary.collection = to.collection.clone();
    }
    Ok(())
}

/// Takes everything under a page along to its collection, also the archived pages.
/// Each of them gets a revision. The caller holds the lock of the organisation.
pub(super) async fn move_under(
    connection: &mut PgConnection,
    actor: &Actor,
    id: &str,
    to: &Destination,
    note: Option<&Note>,
) -> Result<(), ApiError> {
    for id in store::under(connection, &actor.organisation_id, id).await? {
        let old = store::load(connection, &actor.organisation_id, &id).await?;
        let mut new = old.clone();
        new.summary.collection = to.collection.clone();
        let action = Action::Changed;
        save(connection, actor, &to.workspace, &old, new, action, note).await?;
    }
    Ok(())
}
