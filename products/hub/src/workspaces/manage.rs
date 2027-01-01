//! Who may change a workspace itself and its members.

use polder_core::{
    accounts::{self, begin_managing},
    auth::Actor,
    domain::Key,
    error::ApiError,
    sign_in::SignIn,
    workspaces::{self, Workspace},
};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use super::store;

/// What someone needs who manages accounts.
const MANAGE: &str = "accounts:write";

/// A workspace that the actor may manage. Only the checks here make one, so a function
/// that writes and asks for it cannot be called without them.
pub(super) struct Managed(Workspace);

impl Managed {
    pub fn workspace(&self) -> &Workspace {
        &self.0
    }
}

/// The workspace with this key that the actor can see.
pub(super) async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Workspace, ApiError> {
    workspaces::find(connection, actor, key).await.map_err(|_| {
        ApiError::not_found(
            format!("There is no workspace {key:?}"),
            "Look up the keys with GET /v1/workspaces",
        )
    })
}

/// Whether the actor may manage this workspace, to show it.
pub(super) async fn may_manage(
    connection: &mut PgConnection,
    actor: &Actor,
    workspace: &Workspace,
) -> Result<bool, sqlx::Error> {
    Ok(actor.require(MANAGE).is_ok()
        || store::is_workspace_admin(connection, actor, &workspace.id).await?)
}

/// For what only an organisation admin may do. One at a time per organisation, so that
/// what is checked here still holds when it is saved.
pub(super) async fn begin_as_organisation_admin(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &Actor,
    key: &str,
) -> Result<(Transaction<'static, Postgres>, Managed), ApiError> {
    let (mut transaction, _) = begin_managing(pool, actor, sign_in.product).await?;
    let workspace = find(&mut transaction, actor, key).await?;
    Ok((transaction, Managed(workspace)))
}

/// For what an organisation admin or an admin of this workspace may do. One at a time per
/// organisation, so that what is checked here still holds when it is saved.
pub(super) async fn begin(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &Actor,
    key: &str,
) -> Result<(Transaction<'static, Postgres>, Managed), ApiError> {
    actor.refuse_agent()?;
    if actor.require(MANAGE).is_ok() {
        return begin_as_organisation_admin(pool, sign_in, actor, key).await;
    }
    actor.require_session("Only a person who is signed in can change a workspace")?;
    let mut transaction = pool.begin().await?;
    accounts::lock(&mut transaction, &actor.organisation_id).await?;
    let workspace = find(&mut transaction, actor, key).await?;
    if !store::is_workspace_admin(&mut transaction, actor, &workspace.id).await? {
        return Err(ApiError::forbidden(
            "missing_permission",
            "Only an admin of this workspace or of the organisation can do this",
            "Ask one of them",
        ));
    }
    Ok((transaction, Managed(workspace)))
}

/// A workspace that the actor may make or change, by its key, because it may not exist yet.
pub(super) struct Saveable<'a> {
    organisation_id: &'a str,
    key: &'a Key,
}

impl Saveable<'_> {
    pub fn organisation_id(&self) -> &str {
        self.organisation_id
    }

    pub fn key(&self) -> &Key {
        self.key
    }
}

/// For making a workspace or changing one. Only an organisation admin makes one.
pub(super) async fn begin_saving<'a>(
    pool: &PgPool,
    sign_in: &SignIn,
    actor: &'a Actor,
    key: &'a Key,
) -> Result<(Transaction<'static, Postgres>, Saveable<'a>), ApiError> {
    let transaction = if actor.require(MANAGE).is_ok() {
        begin_managing(pool, actor, sign_in.product).await?.0
    } else {
        // One that cannot be seen is answered like a new one.
        let mut connection = pool.acquire().await?;
        if find(&mut connection, actor, key.as_str()).await.is_err() {
            actor.require(MANAGE)?;
        }
        drop(connection);
        begin(pool, sign_in, actor, key.as_str()).await?.0
    };
    let saveable = Saveable {
        organisation_id: &actor.organisation_id,
        key,
    };
    Ok((transaction, saveable))
}
