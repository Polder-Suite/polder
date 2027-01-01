//! What people may do here, and who may change that.
//!
//! Nobody can give or take permissions that they do not have themselves.

use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use crate::{auth::Actor, error::ApiError, server::Product};

pub(crate) const MANAGE: &str = "accounts:write";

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

/// Changes to accounts and tokens happen one at a time per organisation, so that what
/// is checked here still holds when the change is saved. The caller checks what
/// this person may do.
pub async fn begin(
    pool: &PgPool,
    actor: &Actor,
    product: &Product,
) -> Result<(Transaction<'static, Postgres>, Manager), ApiError> {
    let mut transaction = pool.begin().await?;
    lock(&mut transaction, &actor.organisation_id).await?;
    // Read again, because the account may have changed in the meantime. This also
    // stops a token of someone without an account.
    let row: Option<ManagerRow> = sqlx::query_as(
        "SELECT p.id AS person_id, a.permissions AS account_permissions,
            t.permissions AS token_permissions
         FROM tokens t
         JOIN people p ON p.organisation_id = t.organisation_id AND p.key = t.person_key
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

pub async fn lock(connection: &mut PgConnection, organisation_id: &str) -> Result<(), sqlx::Error> {
    // This does not hold up other requests, which only refer to the organisation.
    sqlx::query("SELECT 1 FROM organisations WHERE id = $1 FOR NO KEY UPDATE")
        .bind(organisation_id)
        .execute(connection)
        .await?;
    Ok(())
}

/// The person whose account changes.
#[derive(sqlx::FromRow)]
pub struct Target {
    pub person_id: String,
    pub has_account: bool,
    pub permissions: Permissions,
}

/// Refuses a person who has more permissions than the manager.
pub async fn find_target(
    connection: &mut PgConnection,
    actor: &Actor,
    manager: &Manager,
    key: &str,
) -> Result<Target, ApiError> {
    let target: Option<Target> = sqlx::query_as(
        "SELECT p.id AS person_id, a.person_id IS NOT NULL AS has_account, a.permissions
         FROM people p
         LEFT JOIN local_accounts a ON a.person_id = p.id
         WHERE p.organisation_id = $1 AND p.key = $2 AND p.deleted_at IS NULL",
    )
    .bind(&actor.organisation_id)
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

/// The caller holds the [`lock`].
pub async fn end_sessions(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
    except: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE tokens SET revoked_at = now()
         WHERE organisation_id = $1 AND person_key = $2 AND is_session AND revoked_at IS NULL
           AND id IS DISTINCT FROM $3",
    )
    .bind(organisation_id)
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
