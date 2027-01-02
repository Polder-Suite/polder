//! API tokens are made in Hub. A product keeps a copy of those that are for it, with the
//! hash and never the secret, and checks requests against that copy. So a token keeps
//! working when Hub is down, and a new or revoked one takes effect at the next copy.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use super::{
    access::{find_known, save_link},
    find_organisation,
    flow::{add_account, local_organisation, permissions_of_new, permissions_of_role},
    openid::Who,
    outgoing::{Caller, Failure},
};
use crate::{
    accounts, audit, auth::ActorKind, config::SuiteSecret, error::ApiError, server::Product,
};

/// What Hub tells a product about the tokens that are for it.
#[derive(Default, Serialize, Deserialize)]
pub struct SharedTokens {
    /// All of them. A copy that is not in here stops working.
    pub tokens: Vec<SharedToken>,
}

#[derive(Serialize, Deserialize)]
pub struct SharedToken {
    pub id: String,
    pub hash: Vec<u8>,
    pub name: String,
    pub kind: ActorKind,
    /// What it may do in the product that asked.
    pub permissions: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    /// The id of the organisation in Hub, and its name.
    pub organisation_id: String,
    pub organisation: String,
    /// Empty for a service.
    pub person: Option<SharedPerson>,
    /// The id in Hub of the one workspace of a token of a service.
    pub workspace: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct SharedPerson {
    pub subject: String,
    pub key: String,
    pub name: String,
    pub admin: bool,
}

impl SharedPerson {
    fn who(&self, token: &SharedToken) -> Who {
        Who {
            subject: self.subject.clone(),
            name: self.name.clone(),
            login: self.key.clone(),
            organisation_id: token.organisation_id.clone(),
            organisation: token.organisation.clone(),
            admin: self.admin,
        }
    }
}

/// When a copy was last used, so that Hub can show it.
#[derive(Serialize, Deserialize, sqlx::FromRow)]
pub struct Used {
    pub id: String,
    pub at: DateTime<Utc>,
}

pub(super) async fn ask(
    caller: &Caller,
    product: &Product,
    secret: &SuiteSecret,
) -> Result<SharedTokens, Failure> {
    let path = format!("/v1/suite/tokens/{}", product.id());
    caller.get(&path, secret.reveal()).await
}

/// Makes the organisations here that a token is for, so that their workspaces can be
/// copied before the tokens are.
pub(super) async fn add_organisations(
    pool: &PgPool,
    product: &Product,
    shared: &SharedTokens,
) -> Result<(), ApiError> {
    for token in &shared.tokens {
        if let Some(person) = &token.person {
            local_organisation(pool, product, &person.who(token)).await?;
        }
    }
    Ok(())
}

/// Makes the copies here the same as what Hub said. Returns how many there are now.
pub(super) async fn apply(
    pool: &PgPool,
    product: &Product,
    shared: &SharedTokens,
) -> Result<usize, ApiError> {
    let ids: Vec<&str> = shared
        .tokens
        .iter()
        .map(|token| token.id.as_str())
        .collect();
    let mut transaction = pool.begin().await?;
    let gone: Vec<(String, String)> = sqlx::query_as(
        "UPDATE tokens SET revoked_at = now()
         WHERE from_hub AND revoked_at IS NULL AND NOT (id = ANY ($1))
         RETURNING organisation_id, id",
    )
    .bind(&ids)
    .fetch_all(&mut *transaction)
    .await?;
    for (organisation_id, id) in gone {
        audit::record_server(
            &mut transaction,
            &organisation_id,
            "token.removed",
            &id,
            json!({}),
        )
        .await?;
    }
    transaction.commit().await?;

    let mut copied = 0;
    let mut failed = Ok(());
    for token in &shared.tokens {
        match copy(pool, product, token).await {
            Ok(true) => copied += 1,
            Ok(false) => {}
            Err(error) => failed = Err(error),
        }
    }
    failed.map(|()| copied)
}

/// Saves all that one token needs, or nothing.
async fn copy(pool: &PgPool, product: &Product, token: &SharedToken) -> Result<bool, ApiError> {
    let mut transaction = pool.begin().await?;
    let works = copy_one(&mut transaction, product, token).await?;
    if works {
        transaction.commit().await?;
    }
    Ok(works)
}

/// False when this token cannot work here, and then nothing may be saved.
async fn copy_one(
    connection: &mut PgConnection,
    product: &Product,
    token: &SharedToken,
) -> Result<bool, ApiError> {
    let Some(found) = find_organisation(&mut *connection, &token.organisation_id).await? else {
        return Ok(false);
    };
    let organisation_id = found.organisation_id.clone();
    accounts::lock(connection, &organisation_id).await?;
    let person_key = match &token.person {
        Some(person) => {
            let who = person.who(token);
            match person_key(connection, product, &organisation_id, &who).await? {
                Some(key) => Some(key),
                None => return Ok(false),
            }
        }
        None => None,
    };
    let workspace_id: Option<String> = match (token.kind, &token.workspace) {
        (ActorKind::Service, Some(hub_id)) => {
            let found: Option<String> = sqlx::query_scalar(
                "SELECT id FROM workspaces WHERE hub_id = $1 AND organisation_id = $2",
            )
            .bind(hub_id)
            .bind(&organisation_id)
            .fetch_optional(&mut *connection)
            .await?;
            match found {
                Some(id) => Some(id),
                None => return Ok(false),
            }
        }
        // Without a workspace it would see nothing.
        (ActorKind::Service, None) => return Ok(false),
        _ => None,
    };
    let permissions: Vec<&str> = token
        .permissions
        .iter()
        .map(String::as_str)
        .filter(|permission| product.permissions.contains(permission))
        .collect();
    let added: bool = sqlx::query_scalar(
        "INSERT INTO tokens (id, organisation_id, name, hash, kind, person_key, permissions,
            is_session, expires_at, created_at, workspace_id, from_hub)
         VALUES ($1, $2, $3, $4, $5, $6, $7, false, $8, $9, $10, true)
         ON CONFLICT (id) DO UPDATE
         SET name = excluded.name, hash = excluded.hash, permissions = excluded.permissions,
             expires_at = excluded.expires_at, revoked_at = NULL
         RETURNING xmax = 0",
    )
    .bind(&token.id)
    .bind(&organisation_id)
    .bind(&token.name)
    .bind(&token.hash)
    .bind(token.kind.as_str())
    .bind(&person_key)
    .bind(&permissions)
    .bind(token.expires_at)
    .bind(token.created_at)
    .bind(&workspace_id)
    .fetch_one(&mut *connection)
    .await?;
    if added {
        let details = json!({ "name": token.name, "kind": token.kind, "person": person_key });
        audit::record_server(
            connection,
            &organisation_id,
            "token.added",
            &token.id,
            details,
        )
        .await?;
    }
    Ok(true)
}

/// Who the person of a token is here. Someone who has not signed in here yet is added,
/// as at their first sign-in. Nothing for someone who has no access.
async fn person_key(
    connection: &mut PgConnection,
    product: &Product,
    organisation_id: &str,
    who: &Who,
) -> Result<Option<String>, ApiError> {
    let has_roles: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM hub_organisations
         WHERE organisation_id = $1 AND has_roles)",
    )
    .bind(organisation_id)
    .fetch_one(&mut *connection)
    .await?;
    let known = find_known(connection, &who.subject).await?;
    if let Some(known) = &known {
        if known.is_blocked || known.organisation_id != organisation_id {
            return Ok(None);
        }
        if known.has_account {
            return Ok(Some(known.key.clone()));
        }
    }
    let permissions = if has_roles {
        Some(permissions_of_role(connection, product, organisation_id, who).await?)
    } else {
        find_organisation(&mut *connection, &who.organisation_id)
            .await?
            .and_then(|found| permissions_of_new(&found, who))
    };
    let Some(permissions) = permissions else {
        return Ok(None);
    };
    if let Some(known) = known {
        sqlx::query("INSERT INTO local_accounts (person_id, permissions) VALUES ($1, $2)")
            .bind(&known.person_id)
            .bind(&permissions)
            .execute(connection)
            .await?;
        return Ok(Some(known.key));
    }
    let (person_id, key) = add_account(connection, organisation_id, who, &permissions).await?;
    save_link(connection, &person_id, &who.subject).await?;
    let details = json!({ "permissions": accounts::to_names(&permissions), "as": who.login });
    audit::record_server(connection, organisation_id, "account.made", &key, details).await?;
    Ok(Some(key))
}

pub(super) async fn used(pool: &PgPool) -> Result<Vec<Used>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, last_used_at AS at FROM tokens
         WHERE from_hub AND revoked_at IS NULL AND last_used_at IS NOT NULL",
    )
    .fetch_all(pool)
    .await
}
