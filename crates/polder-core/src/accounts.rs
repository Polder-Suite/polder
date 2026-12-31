//! What people may do here, and who may change that.
//!
//! Nobody can give or take permissions that they do not have themselves.

use std::sync::Arc;

use axum::{
    Extension, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::delete,
};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use crate::{audit, auth::Actor, error::ApiError, server::Product, sign_in::SignIn};

pub(crate) const MANAGE: &str = "accounts:write";

/// For a product. In Hub itself nobody loses their account.
pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/people/{key}/sign-in", delete(remove_account))
}

/// Empty means all permissions of the product, also those of later versions.
pub type Permissions = Option<Vec<String>>;

/// Whether someone with `own` permissions has all of `other`.
pub fn covers(own: &Permissions, other: &Permissions) -> bool {
    match (own, other) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(own), Some(other)) => other.iter().all(|permission| own.contains(permission)),
    }
}

/// How the API writes permissions: `["all"]`, or the names.
pub fn to_names(permissions: &Permissions) -> Value {
    match permissions {
        None => json!(["all"]),
        Some(names) => json!(names),
    }
}

pub fn from_names(names: Vec<String>, product: &Product) -> Result<Permissions, ApiError> {
    if names == ["all"] {
        return Ok(None);
    }
    if names.is_empty() {
        return Err(ApiError::invalid(
            "There are no permissions",
            "Choose at least one, or send [\"all\"]",
        ));
    }
    check_names(&names, product)?;
    Ok(Some(names))
}

/// For a list of names, where `all` is not one of them.
pub(crate) fn check_names(names: &[String], product: &Product) -> Result<(), ApiError> {
    let some_of = || format!("Send some of these: {}", product.permissions.join(", "));
    let unknown = |name: &&String| !product.permissions.contains(&name.as_str());
    if let Some(name) = names.iter().find(unknown) {
        return Err(ApiError::invalid(
            format!("There is no permission {name:?}"),
            some_of(),
        ));
    }
    if names.is_empty() {
        return Err(ApiError::invalid("There are no permissions", some_of()));
    }
    Ok(())
}

/// The person who manages accounts or tokens in this request.
pub struct Manager {
    pub person_id: String,
    pub permissions: Permissions,
}

impl Manager {
    pub fn require_covers(&self, other: &Permissions) -> Result<(), ApiError> {
        if covers(&self.permissions, other) {
            Ok(())
        } else {
            Err(more_than_you_have())
        }
    }

    /// For what changes how everybody signs in.
    pub fn require_all(&self) -> Result<(), ApiError> {
        self.require_covers(&None)
    }

    /// Accounts, tokens of other people and tokens of services.
    pub(crate) fn require_manage(&self) -> Result<(), ApiError> {
        if covers(&self.permissions, &Some(vec![MANAGE.to_owned()])) {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "missing_permission",
                format!("You do not have the permission {MANAGE}"),
                "Ask someone who manages accounts",
            ))
        }
    }
}

#[derive(sqlx::FromRow)]
struct ManagerRow {
    person_id: String,
    account_permissions: Permissions,
    token_permissions: Vec<String>,
}

/// For accounts of other people.
pub async fn begin_managing(
    pool: &PgPool,
    actor: &Actor,
    product: &Product,
) -> Result<(Transaction<'static, Postgres>, Manager), ApiError> {
    actor.refuse_agent()?;
    actor.require(MANAGE)?;
    actor.person()?;
    let (transaction, manager) = begin(pool, actor, product).await?;
    manager.require_manage()?;
    Ok((transaction, manager))
}

/// Changes to accounts and tokens happen one at a time per workspace, so that what
/// is checked here still holds when the change is saved. The caller checks what
/// this person may do.
pub async fn begin(
    pool: &PgPool,
    actor: &Actor,
    product: &Product,
) -> Result<(Transaction<'static, Postgres>, Manager), ApiError> {
    let mut transaction = pool.begin().await?;
    lock(&mut transaction, &actor.workspace_id).await?;
    // Read again, because the account may have changed in the meantime. This also
    // stops a token of someone without an account.
    let row: Option<ManagerRow> = sqlx::query_as(
        "SELECT p.id AS person_id, a.permissions AS account_permissions,
            t.permissions AS token_permissions
         FROM tokens t
         JOIN people p ON p.workspace_id = t.workspace_id AND p.key = t.person_key
         JOIN local_accounts a ON a.person_id = p.id
         WHERE t.id = $1 AND t.revoked_at IS NULL",
    )
    .bind(&actor.token_id)
    .fetch_optional(&mut *transaction)
    .await?;
    let row = row.ok_or_else(|| {
        ApiError::forbidden(
            "account_required",
            "Only someone who can sign in here can manage accounts and tokens",
            "Ask a person who has an account",
        )
    })?;
    let permissions = if actor.is_session {
        row.account_permissions
    } else {
        within_token(row.account_permissions, row.token_permissions, product)
    };
    let manager = Manager {
        person_id: row.person_id,
        permissions,
    };
    Ok((transaction, manager))
}

/// A token can do no more than the account of its person.
fn within_token(account: Permissions, token: Vec<String>, product: &Product) -> Permissions {
    match account {
        None => {
            let has_all = product
                .permissions
                .iter()
                .all(|permission| token.iter().any(|granted| granted == permission));
            (!has_all).then_some(token)
        }
        Some(mut account) => {
            account.retain(|permission| token.contains(permission));
            Some(account)
        }
    }
}

pub async fn lock(connection: &mut PgConnection, workspace_id: &str) -> Result<(), sqlx::Error> {
    // This does not hold up other requests, which only refer to the workspace.
    sqlx::query("SELECT 1 FROM workspaces WHERE id = $1 FOR NO KEY UPDATE")
        .bind(workspace_id)
        .execute(connection)
        .await?;
    Ok(())
}

/// The person whose account changes.
#[derive(sqlx::FromRow)]
pub(crate) struct Target {
    pub person_id: String,
    pub has_account: bool,
    pub permissions: Permissions,
}

/// Refuses a person who has more permissions than the manager.
pub(crate) async fn find_target(
    connection: &mut PgConnection,
    actor: &Actor,
    manager: &Manager,
    key: &str,
) -> Result<Target, ApiError> {
    let target: Option<Target> = sqlx::query_as(
        "SELECT p.id AS person_id, a.person_id IS NOT NULL AS has_account, a.permissions
         FROM people p
         LEFT JOIN local_accounts a ON a.person_id = p.id
         WHERE p.workspace_id = $1 AND p.key = $2",
    )
    .bind(&actor.workspace_id)
    .bind(key)
    .fetch_optional(connection)
    .await?;
    let target = target.ok_or_else(|| {
        ApiError::not_found(
            format!("There is no person {key:?}"),
            "Look up the key with GET /v1/people",
        )
    })?;
    if target.has_account {
        manager.require_covers(&target.permissions)?;
    }
    Ok(target)
}

pub fn more_than_you_have() -> ApiError {
    ApiError::forbidden(
        "more_than_you_have",
        "This needs permissions that you do not have yourself",
        "Ask someone who has all permissions",
    )
}

/// Someone who can give all permissions must stay, because nobody else could give those
/// again. `permissions` are those that this person loses.
pub(crate) async fn check_someone_stays(
    connection: &mut PgConnection,
    workspace_id: &str,
    person_id: &str,
    permissions: &Permissions,
) -> Result<(), ApiError> {
    let someone_stays: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM local_accounts a
            JOIN people p ON p.id = a.person_id
            LEFT JOIN linked_people l ON l.person_id = p.id
            WHERE p.workspace_id = $1 AND p.id <> $2
              AND (a.password_hash IS NOT NULL
                   OR l.hub_id = (SELECT hub_id FROM hub_connection))
              AND (a.permissions IS NULL OR ($3 AND $4 = ANY (a.permissions))))",
    )
    .bind(workspace_id)
    .bind(person_id)
    .bind(permissions.is_some())
    .bind(MANAGE)
    .fetch_one(connection)
    .await?;
    if someone_stays {
        return Ok(());
    }
    Err(ApiError::conflict(
        "last_account",
        "Nobody else can manage all accounts",
        "Give someone else all permissions first",
    ))
}

async fn remove_account(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    let (mut transaction, manager) = begin_managing(&pool, &actor, sign_in.product).await?;
    let target = find_target(&mut transaction, &actor, &manager, &key).await?;
    if !target.has_account {
        return Err(ApiError::not_found(
            "This person has no account",
            "Look up who has one with GET /v1/people",
        ));
    }
    check_someone_stays(
        &mut transaction,
        &actor.workspace_id,
        &target.person_id,
        &target.permissions,
    )
    .await?;
    sqlx::query("DELETE FROM sign_in_links WHERE person_id = $1")
        .bind(&target.person_id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("DELETE FROM local_accounts WHERE person_id = $1")
        .bind(&target.person_id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("UPDATE linked_people SET removed_at = now() WHERE person_id = $1")
        .bind(&target.person_id)
        .execute(&mut *transaction)
        .await?;
    // Sessions, personal tokens and agents of this person. Tokens of a service belong
    // to the workspace, also when this person made them.
    let revoked: Vec<bool> = sqlx::query_scalar(
        "UPDATE tokens SET revoked_at = now()
         WHERE workspace_id = $1 AND person_key = $2 AND revoked_at IS NULL
         RETURNING is_session",
    )
    .bind(&actor.workspace_id)
    .bind(&key)
    .fetch_all(&mut *transaction)
    .await?;
    let revoked = revoked.iter().filter(|is_session| !**is_session).count();
    let details = json!({ "tokens_revoked": revoked });
    audit::record(&mut transaction, &actor, "account.removed", &key, details).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The caller holds the [`lock`].
pub async fn end_sessions(
    connection: &mut PgConnection,
    workspace_id: &str,
    key: &str,
    except: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tokens SET revoked_at = now()
         WHERE workspace_id = $1 AND person_key = $2 AND is_session AND revoked_at IS NULL
           AND id IS DISTINCT FROM $3",
    )
    .bind(workspace_id)
    .bind(key)
    .bind(except)
    .execute(connection)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(names: &[&str]) -> Permissions {
        Some(names.iter().map(|name| (*name).to_owned()).collect())
    }

    #[test]
    fn all_is_more_than_every_list() {
        assert!(covers(&None, &None));
        assert!(covers(&None, &some(&["a"])));
        assert!(covers(&some(&["a", "b"]), &some(&["b"])));
        assert!(!covers(&some(&["a"]), &some(&["a", "b"])));
        assert!(!covers(&some(&["a", "b"]), &None));
    }
}
