//! The queries on tokens and the products that they work on.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use polder_core::{
    auth::{Actor, ActorKind},
    hub::{SharedPerson, SharedToken, Used},
};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};

const HUB: &str = "hub";

/// Has no secret and no hash, so that it is safe to show.
#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Token {
    pub id: String,
    pub name: String,
    pub kind: ActorKind,
    /// The key of the person, or of the person an agent acts for.
    pub person: Option<String>,
    pub person_name: Option<String>,
    /// What it may do in Hub itself.
    #[serde(skip)]
    pub permissions: Vec<String>,
    #[serde(skip)]
    pub works_here: bool,
    /// What it may do in each product that it works on.
    #[sqlx(skip)]
    pub products: BTreeMap<String, Vec<String>>,
    /// Empty for a token from the command line.
    pub made_by: Option<String>,
    pub created_at: DateTime<Utc>,
    /// Empty when it never expires.
    pub expires_at: Option<DateTime<Utc>>,
    /// In any product. Up to an hour too early.
    pub last_used_at: Option<DateTime<Utc>>,
    /// Empty for a token that was not revoked.
    pub revoked_at: Option<DateTime<Utc>>,
    /// The key of the only workspace of a token of a service.
    pub workspace: Option<String>,
    #[serde(skip)]
    pub workspace_id: Option<String>,
}

macro_rules! select_tokens {
    () => {
        "SELECT id, name, kind, person_key AS person, person_name, permissions, works_here,
            made_by, created_at, expires_at, last_used_at, revoked_at, workspace_id,
            (SELECT key FROM workspaces w WHERE w.id = t.workspace_id) AS workspace
         FROM all_api_tokens t"
    };
}

/// Those that `actor` may see: all with `sees_all`, and else their own and those of the
/// services of the workspaces in `managed`. With `revoked`, those that were revoked in the
/// last 30 days, and else those that were not.
pub(super) async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
    sees_all: bool,
    managed: &[String],
    revoked: bool,
) -> Result<Vec<Token>, sqlx::Error> {
    let mut tokens: Vec<Token> = sqlx::query_as(concat!(
        select_tokens!(),
        " WHERE organisation_id = $1 AND ($2 OR id = $3 OR ($4 AND person_key = $5)
            OR (kind = 'service' AND workspace_id = ANY ($6)))
           AND CASE WHEN $7 THEN revoked_at > now() - interval '30 days'
                    ELSE revoked_at IS NULL END
         ORDER BY revoked_at DESC, created_at DESC, id DESC"
    ))
    .bind(&actor.organisation_id)
    .bind(sees_all)
    .bind(&actor.token_id)
    .bind(actor.is_session)
    .bind(&actor.person_key)
    .bind(managed)
    .bind(revoked)
    .fetch_all(&mut *connection)
    .await?;
    add_products(connection, &mut tokens).await?;
    Ok(tokens)
}

pub(super) async fn find(
    connection: &mut PgConnection,
    organisation_id: &str,
    id: &str,
) -> Result<Option<Token>, sqlx::Error> {
    let token: Option<Token> = sqlx::query_as(concat!(
        select_tokens!(),
        " WHERE organisation_id = $1 AND id = $2 AND revoked_at IS NULL"
    ))
    .bind(organisation_id)
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(token) = token else {
        return Ok(None);
    };
    let mut tokens = [token];
    add_products(connection, &mut tokens).await?;
    let [token] = tokens;
    Ok(Some(token))
}

#[derive(sqlx::FromRow)]
struct ProductRow {
    token_id: String,
    product: String,
    permissions: Vec<String>,
    last_used_at: Option<DateTime<Utc>>,
}

async fn add_products(
    connection: &mut PgConnection,
    tokens: &mut [Token],
) -> Result<(), sqlx::Error> {
    let ids: Vec<&str> = tokens.iter().map(|token| token.id.as_str()).collect();
    // A token never does more than its person may do now.
    let rows: Vec<ProductRow> = sqlx::query_as(
        "SELECT tp.token_id, tp.product, tp.last_used_at,
            CASE WHEN a.permissions IS NULL OR 'accounts:write' = ANY (a.permissions)
                 THEN tp.permissions
                 ELSE array_remove(tp.permissions, 'accounts:write') END AS permissions
         FROM token_products tp
         JOIN tokens t ON t.id = tp.token_id
         LEFT JOIN people p ON p.organisation_id = t.organisation_id AND p.key = t.person_key
         LEFT JOIN local_accounts a ON a.person_id = p.id
         WHERE tp.token_id = ANY ($1)",
    )
    .bind(&ids)
    .fetch_all(connection)
    .await?;
    let mut of_token: HashMap<String, Vec<ProductRow>> = HashMap::new();
    for row in rows {
        of_token.entry(row.token_id.clone()).or_default().push(row);
    }
    for token in tokens {
        if token.works_here {
            token
                .products
                .insert(HUB.to_owned(), token.permissions.clone());
        }
        for row in of_token.remove(&token.id).unwrap_or_default() {
            token.last_used_at = token.last_used_at.max(row.last_used_at);
            token.products.insert(row.product, row.permissions);
        }
    }
    Ok(())
}

/// The ids of the workspaces that this person is an admin of.
pub(super) async fn administers(
    connection: &mut PgConnection,
    actor: &Actor,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT m.workspace_id FROM workspace_members m
         JOIN people p ON p.id = m.subject AND p.organisation_id = m.organisation_id
         WHERE m.role = 'admin' AND p.organisation_id = $1 AND p.key = $2",
    )
    .bind(&actor.organisation_id)
    .bind(&actor.person_key)
    .fetch_all(connection)
    .await
}

/// `except` is the id of the token that gets the name.
pub(super) async fn is_name_taken(
    connection: &mut PgConnection,
    organisation_id: &str,
    person_key: Option<&str>,
    name: &str,
    workspace_id: Option<&str>,
    except: Option<&str>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM api_tokens
         WHERE organisation_id = $1 AND person_key IS NOT DISTINCT FROM $2 AND name = $3
           AND workspace_id IS NOT DISTINCT FROM $4 AND id IS DISTINCT FROM $5
           AND (expires_at IS NULL OR expires_at > now()))",
    )
    .bind(organisation_id)
    .bind(person_key)
    .bind(name)
    .bind(workspace_id)
    .bind(except)
    .fetch_one(connection)
    .await
}

/// `hub` is whether it works in Hub itself, and `products` are the others.
pub(super) async fn save_products(
    connection: &mut PgConnection,
    id: &str,
    hub: bool,
    products: &BTreeMap<String, Vec<String>>,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE tokens SET works_here = $2 WHERE id = $1")
        .bind(id)
        .bind(hub)
        .execute(&mut *connection)
        .await?;
    for (product, permissions) in products {
        sqlx::query(
            "INSERT INTO token_products (token_id, product, permissions) VALUES ($1, $2, $3)",
        )
        .bind(id)
        .bind(product)
        .bind(permissions)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

pub(super) async fn rename(
    connection: &mut PgConnection,
    id: &str,
    name: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE tokens SET name = $2 WHERE id = $1 AND revoked_at IS NULL")
        .bind(id)
        .bind(name)
        .execute(connection)
        .await?;
    Ok(())
}

pub(super) async fn revoke(connection: &mut PgConnection, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE tokens SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(id)
        .execute(connection)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Shared {
    id: String,
    hash: Vec<u8>,
    name: String,
    kind: ActorKind,
    permissions: Vec<String>,
    expires_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    organisation_id: String,
    organisation: String,
    subject: Option<String>,
    key: Option<String>,
    person_name: Option<String>,
    admin: bool,
    workspace: Option<String>,
}

/// Every token that works on this product now.
pub(super) async fn for_product(
    pool: &PgPool,
    product: &str,
) -> Result<Vec<SharedToken>, sqlx::Error> {
    let found: Vec<Shared> = sqlx::query_as(
        "SELECT t.id, t.hash, t.name, t.kind, t.expires_at, t.created_at, t.organisation_id,
            o.name AS organisation, p.id AS subject, p.key, p.name AS person_name,
            t.workspace_id AS workspace,
            coalesce(a.person_id IS NOT NULL
                AND (a.permissions IS NULL OR 'accounts:write' = ANY (a.permissions)), false)
                AS admin,
            CASE WHEN t.kind = 'service' OR a.permissions IS NULL
                     OR 'accounts:write' = ANY (a.permissions) THEN tp.permissions
                 ELSE array_remove(tp.permissions, 'accounts:write') END AS permissions
         FROM token_products tp
         JOIN tokens t ON t.id = tp.token_id
         JOIN organisations o ON o.id = t.organisation_id
         LEFT JOIN people p ON p.organisation_id = t.organisation_id AND p.key = t.person_key
         LEFT JOIN local_accounts a ON a.person_id = p.id
         WHERE tp.product = $1 AND t.revoked_at IS NULL
           AND (t.expires_at IS NULL OR t.expires_at > now())
           AND (t.kind = 'service' OR (a.person_id IS NOT NULL AND p.deleted_at IS NULL
               AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = p.id)))
         ORDER BY t.created_at, t.id",
    )
    .bind(product)
    .fetch_all(pool)
    .await?;
    Ok(found
        .into_iter()
        .map(|found| SharedToken {
            person: match (found.subject, found.key, found.person_name) {
                (Some(subject), Some(key), Some(name)) => Some(SharedPerson {
                    subject,
                    key,
                    name,
                    admin: found.admin,
                }),
                _ => None,
            },
            id: found.id,
            hash: found.hash,
            name: found.name,
            kind: found.kind,
            permissions: found.permissions,
            expires_at: found.expires_at,
            created_at: found.created_at,
            organisation_id: found.organisation_id,
            organisation: found.organisation,
            workspace: found.workspace,
        })
        .collect())
}

pub(super) async fn save_use(
    pool: &PgPool,
    product: &str,
    used: &[Used],
) -> Result<(), sqlx::Error> {
    let ids: Vec<&str> = used.iter().map(|used| used.id.as_str()).collect();
    let at: Vec<DateTime<Utc>> = used.iter().map(|used| used.at).collect();
    sqlx::query(
        "UPDATE token_products tp SET last_used_at = greatest(tp.last_used_at, u.at)
         FROM unnest($2::text[], $3::timestamptz[]) AS u(id, at)
         WHERE tp.token_id = u.id AND tp.product = $1",
    )
    .bind(product)
    .bind(&ids)
    .bind(&at)
    .execute(pool)
    .await?;
    Ok(())
}
