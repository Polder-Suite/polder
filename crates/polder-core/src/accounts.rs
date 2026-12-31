//! Who can sign in: links to choose a password, changing it, and removing an account.
//!
//! Whoever makes a link for someone can also use it, and so become that person.
//! That is why it has its own permission, never goes to someone with more
//! permissions than the maker, and is refused for agents.

use std::{sync::Arc, time::Instant};

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, post, put},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};

use crate::{
    audit,
    auth::{self, Actor},
    error::ApiError,
    http::Body,
    hub::Connection,
    password,
    server::Product,
    sign_in::{self, Account, SignIn},
};

pub(crate) const MANAGE: &str = "accounts:write";
const LINK_DAYS: i32 = 7;

/// These are `PUT` and not `POST` on purpose. With an `Idempotency-Key` the
/// answer to a `POST` is stored, which would keep the secret of a link, and so is
/// a fast hash of the request, which would make a password easy to guess.
pub(crate) fn routes() -> Router<PgPool> {
    Router::new()
        .route(
            "/people/{key}/sign-in-link",
            put(make_link).delete(withdraw_link),
        )
        .route("/people/{key}/sign-in", delete(remove_account))
        .route("/session/password", put(change_password))
}

/// For someone who cannot sign in yet. Here an `Idempotency-Key` does nothing.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/sign-in-links/look-up", post(look_up))
        .route("/sign-in-links/use", post(use_link))
}

/// Empty means all permissions of the product, also those of later versions.
pub(crate) type Permissions = Option<Vec<String>>;

/// Whether someone with `own` permissions has all of `other`.
fn covers(own: &Permissions, other: &Permissions) -> bool {
    match (own, other) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(own), Some(other)) => other.iter().all(|permission| own.contains(permission)),
    }
}

/// How the API writes permissions: `["all"]`, or the names.
fn to_names(permissions: &Permissions) -> Value {
    match permissions {
        None => json!(["all"]),
        Some(names) => json!(names),
    }
}

fn from_names(names: Vec<String>, product: &Product) -> Result<Permissions, ApiError> {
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
    permissions: Permissions,
}

impl Manager {
    pub(crate) fn require_covers(&self, other: &Permissions) -> Result<(), ApiError> {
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

pub(crate) async fn begin_managing(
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

pub(crate) async fn lock(
    connection: &mut PgConnection,
    workspace_id: &str,
) -> Result<(), sqlx::Error> {
    // This does not hold up other requests, which only refer to the workspace.
    sqlx::query("SELECT 1 FROM workspaces WHERE id = $1 FOR NO KEY UPDATE")
        .bind(workspace_id)
        .execute(connection)
        .await?;
    Ok(())
}

/// The person whose sign-in changes.
#[derive(sqlx::FromRow)]
struct Target {
    person_id: String,
    has_account: bool,
    permissions: Permissions,
    has_link: bool,
    link_permissions: Permissions,
}

/// Refuses a person who has, or is invited with, more permissions than the manager.
async fn find_target(
    connection: &mut PgConnection,
    actor: &Actor,
    manager: &Manager,
    key: &str,
) -> Result<Target, ApiError> {
    let target: Option<Target> = sqlx::query_as(
        "SELECT p.id AS person_id, a.person_id IS NOT NULL AS has_account, a.permissions,
            l.person_id IS NOT NULL AS has_link, l.permissions AS link_permissions
         FROM people p
         LEFT JOIN local_accounts a ON a.person_id = p.id
         LEFT JOIN sign_in_links l ON l.person_id = p.id AND l.expires_at > now()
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
    let is_allowed = if target.has_account {
        covers(&manager.permissions, &target.permissions)
    } else {
        !target.has_link || covers(&manager.permissions, &target.link_permissions)
    };
    if is_allowed {
        Ok(target)
    } else {
        Err(more_than_you_have())
    }
}

fn more_than_you_have() -> ApiError {
    ApiError::forbidden(
        "more_than_you_have",
        "This needs permissions that you do not have yourself",
        "Ask someone who has all permissions",
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewLink {
    /// Needed for a new account, and refused for one that exists.
    permissions: Option<Vec<String>>,
}

async fn make_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
    Body(new): Body<NewLink>,
) -> Result<Json<Value>, ApiError> {
    let (mut transaction, manager) = begin_managing(&pool, &actor, sign_in.product).await?;
    let target = find_target(&mut transaction, &actor, &manager, &key).await?;
    let permissions = match (new.permissions, target.has_account) {
        (Some(names), false) => {
            let permissions = from_names(names, sign_in.product)?;
            manager.require_covers(&permissions)?;
            permissions
        }
        (None, true) => None,
        (None, false) => {
            return Err(ApiError::invalid(
                "This person has no account yet, so the link needs permissions",
                "Send permissions, for example [\"people:read\"] or [\"all\"]",
            ));
        }
        (Some(_), true) => {
            return Err(ApiError::conflict(
                "has_account",
                "This person can already sign in, and keeps the same permissions",
                "Leave out permissions to make a link for a new password",
            ));
        }
    };
    // Otherwise a stolen session could get around the current password. A token
    // may, because that is the way back in for whoever runs the server.
    if actor.is_session && target.person_id == manager.person_id {
        return Err(ApiError::invalid(
            "You cannot make a link for yourself",
            "Change your password with PUT /v1/session/password",
        ));
    }
    let secret = auth::new_secret()?;
    let expires_at: DateTime<Utc> = sqlx::query_scalar(
        "INSERT INTO sign_in_links (person_id, hash, is_reset, permissions, made_by, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(days => $6))
         ON CONFLICT (person_id) DO UPDATE
         SET hash = excluded.hash, is_reset = excluded.is_reset,
             permissions = excluded.permissions, made_by = excluded.made_by,
             expires_at = excluded.expires_at
         RETURNING expires_at",
    )
    .bind(&target.person_id)
    .bind(auth::hash(&secret))
    .bind(target.has_account)
    .bind(&permissions)
    .bind(&manager.person_id)
    .bind(LINK_DAYS)
    .fetch_one(&mut *transaction)
    .await?;
    let (action, details) = if target.has_account {
        ("password_link.made", json!({ "expires_at": expires_at }))
    } else {
        let permissions = to_names(&permissions);
        (
            "invitation.made",
            json!({ "expires_at": expires_at, "permissions": permissions }),
        )
    };
    audit::record(&mut transaction, &actor, action, &key, details).await?;
    transaction.commit().await?;
    Ok(Json(json!({ "secret": secret, "expires_at": expires_at })))
}

async fn withdraw_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    let (mut transaction, manager) = begin_managing(&pool, &actor, sign_in.product).await?;
    let target = find_target(&mut transaction, &actor, &manager, &key).await?;
    if !target.has_link {
        return Err(ApiError::not_found(
            "This person has no open link",
            "It may be used, withdrawn or expired already",
        ));
    }
    delete_link(&mut transaction, &target.person_id).await?;
    audit::record(&mut transaction, &actor, "link.withdrawn", &key, json!({})).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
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
            "Withdraw an open invitation with DELETE /v1/people/{key}/sign-in-link",
        ));
    }
    // Someone with all permissions must stay as well. Without one, nobody could
    // give those permissions again.
    let someone_stays: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM local_accounts a JOIN people p ON p.id = a.person_id
            WHERE p.workspace_id = $1 AND p.id <> $2
              AND a.password_hash IS NOT NULL
              AND (a.permissions IS NULL OR ($3 AND $4 = ANY (a.permissions))))",
    )
    .bind(&actor.workspace_id)
    .bind(&target.person_id)
    .bind(target.permissions.is_some())
    .bind(MANAGE)
    .fetch_one(&mut *transaction)
    .await?;
    if !someone_stays {
        return Err(ApiError::conflict(
            "last_account",
            "Nobody else can manage all accounts",
            "Invite someone with all permissions first",
        ));
    }
    sqlx::query("DELETE FROM sign_in_links WHERE person_id = $1 OR made_by = $1")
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

async fn delete_link(connection: &mut PgConnection, person_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sign_in_links WHERE person_id = $1")
        .bind(person_id)
        .execute(connection)
        .await?;
    Ok(())
}

pub(crate) async fn end_sessions(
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Secret {
    secret: String,
}

#[derive(sqlx::FromRow)]
pub(crate) struct Link {
    pub workspace_id: String,
    workspace: String,
    pub key: String,
    name: String,
    pub is_reset: bool,
    expires_at: DateTime<Utc>,
    /// With Hub, only someone with all permissions still uses one.
    can_choose_password: bool,
}

pub(crate) async fn find_link(pool: &PgPool, hash: &[u8]) -> Result<Option<Link>, sqlx::Error> {
    sqlx::query_as(
        "SELECT w.id AS workspace_id, w.name AS workspace, p.key, p.name, l.is_reset, l.expires_at,
            NOT EXISTS (SELECT 1 FROM hub_connection WHERE confirmed_at IS NOT NULL)
            OR CASE WHEN l.is_reset
                THEN a.permissions IS NULL ELSE l.permissions IS NULL END AS can_choose_password
         FROM sign_in_links l
         LEFT JOIN local_accounts a ON a.person_id = l.person_id
         JOIN people p ON p.id = l.person_id
         JOIN workspaces w ON w.id = p.workspace_id
         WHERE l.hash = $1 AND l.expires_at > now()",
    )
    .bind(hash)
    .fetch_optional(pool)
    .await
}

/// One answer for every link that does not work, so that it tells nothing.
pub(crate) fn not_valid(sign_in: &SignIn) -> Result<Response, ApiError> {
    match sign_in.count_wrong(b"link") {
        Some(refusal) => Ok(refusal),
        None => Err(ApiError::not_found(
            "This link does not work",
            "It may be used, withdrawn or too old. Ask for a new one.",
        )),
    }
}

/// The secret is in the body, because servers and proxies log addresses.
async fn look_up(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(Secret { secret }): Body<Secret>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let Some(link) = find_link(&pool, &auth::hash(&secret)).await? else {
        return not_valid(&sign_in);
    };
    let hub = Connection::find(&pool).await?;
    Ok(Json(json!({
        "workspace": { "name": link.workspace },
        "person": { "key": link.key, "name": link.name },
        "is_reset": link.is_reset,
        "expires_at": link.expires_at,
        "sign_in_with": hub.as_ref().map(Connection::shown),
        "can_choose_password": link.can_choose_password,
    }))
    .into_response())
}

fn password_not_used() -> ApiError {
    ApiError::conflict(
        "password_not_used",
        "Only people with all permissions have a password for this product",
        "Sign in with Polder Hub",
    )
}

/// Of two uses at once, only one finds the link. The caller holds the lock.
pub(crate) async fn take_link(
    connection: &mut PgConnection,
    hash: &[u8],
) -> Result<Option<(String, Permissions)>, sqlx::Error> {
    sqlx::query_as(
        "DELETE FROM sign_in_links WHERE hash = $1 AND expires_at > now()
         RETURNING person_id, permissions",
    )
    .bind(hash)
    .fetch_optional(connection)
    .await
}

/// Each kind of link only does its own part. One for an account that exists can never
/// make one, and an invitation never changes one that exists. Returns nothing when
/// the link does not fit anymore. Without a new password, the old one stays.
pub(crate) async fn save_account(
    connection: &mut PgConnection,
    person_id: &str,
    is_reset: bool,
    permissions: &Permissions,
    password_hash: Option<&str>,
) -> Result<Option<Permissions>, sqlx::Error> {
    if is_reset {
        return sqlx::query_scalar(
            "UPDATE local_accounts SET password_hash = coalesce($2, password_hash)
             WHERE person_id = $1 RETURNING permissions",
        )
        .bind(person_id)
        .bind(password_hash)
        .fetch_optional(connection)
        .await;
    }
    sqlx::query_scalar(
        "INSERT INTO local_accounts (person_id, password_hash, permissions)
         VALUES ($1, $2, $3) ON CONFLICT (person_id) DO NOTHING RETURNING permissions",
    )
    .bind(person_id)
    .bind(password_hash)
    .bind(permissions)
    .fetch_optional(connection)
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UseLink {
    secret: String,
    password: String,
}

async fn use_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(new): Body<UseLink>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let hash = auth::hash(&new.secret);
    // Checked before the password is hashed, which is a lot of work.
    let Some(link) = find_link(&pool, &hash).await? else {
        return not_valid(&sign_in);
    };
    if !link.can_choose_password {
        return Err(password_not_used());
    }
    password::check_length(&new.password)?;
    let password_hash = password::hash(new.password).await?;

    let mut transaction = pool.begin().await?;
    lock(&mut transaction, &link.workspace_id).await?;
    let Some((person_id, asked)) = take_link(&mut transaction, &hash).await? else {
        return not_valid(&sign_in);
    };
    let password_hash = Some(password_hash.as_str());
    let saved = save_account(
        &mut transaction,
        &person_id,
        link.is_reset,
        &asked,
        password_hash,
    )
    .await?;
    let Some(permissions) = saved else {
        return not_valid(&sign_in);
    };
    end_sessions(&mut transaction, &link.workspace_id, &link.key, None).await?;
    let account = Account {
        person_id,
        workspace_id: link.workspace_id,
        permissions,
    };
    let (actor, secret) =
        sign_in::start_session(&mut transaction, &sign_in, account, &link.key).await?;
    let action = if link.is_reset {
        "password.reset"
    } else {
        "account.made"
    };
    audit::record(&mut transaction, &actor, action, &link.key, json!({})).await?;
    transaction.commit().await?;
    sign_in::signed_in(&pool, &sign_in, StatusCode::OK, &actor, &secret).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewPassword {
    /// Left out only by someone who has no password here yet.
    current_password: Option<String>,
    new_password: String,
}

#[derive(sqlx::FromRow)]
struct Own {
    person_id: String,
    password_hash: Option<String>,
    can_have_password: bool,
    signed_in_just_now: bool,
}

async fn change_password(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(new): Body<NewPassword>,
) -> Result<Response, ApiError> {
    actor.require_session("Only a person who is signed in can change their password")?;
    let key = actor.person()?;
    password::check_length(&new.new_password)?;
    let own: Own = sqlx::query_as(
        "SELECT a.person_id, a.password_hash,
            a.permissions IS NULL OR NOT EXISTS
                (SELECT 1 FROM hub_connection WHERE confirmed_at IS NOT NULL)
                AS can_have_password,
            t.created_at > now() - interval '10 minutes' AS signed_in_just_now
         FROM local_accounts a
         JOIN people p ON p.id = a.person_id
         JOIN tokens t ON t.id = $3
         WHERE p.workspace_id = $1 AND p.key = $2",
    )
    .bind(&actor.workspace_id)
    .bind(key)
    .bind(&actor.token_id)
    .fetch_one(&pool)
    .await?;
    if !own.can_have_password {
        return Err(password_not_used());
    }
    if let Some(current_hash) = &own.password_hash {
        // The same count as when this browser signs in again.
        let guess_key = sign_in::browser_guess_key(&actor.token_id);
        if let Err(wait) = sign_in.limiter.try_now(&guess_key, Instant::now()) {
            return Ok(sign_in::too_many_tries(wait));
        }
        let current = new.current_password.unwrap_or_default();
        if !password::matches(current, Some(current_hash.clone())).await? {
            // Not a 401, because the session itself is fine.
            return Err(ApiError::forbidden(
                "wrong_password",
                "The current password is not right",
                "Try again, or ask someone who manages accounts for a link to choose a new one",
            ));
        }
        sign_in.limiter.give_back(&guess_key);
    } else if !own.signed_in_just_now {
        // Otherwise a stolen session could be turned into a password that stays.
        return Err(ApiError::forbidden(
            "sign_in_again",
            "You signed in too long ago to choose a first password",
            "Sign out, sign in again and choose it within 10 minutes",
        ));
    }
    let password_hash = password::hash(new.new_password).await?;

    let mut transaction = pool.begin().await?;
    lock(&mut transaction, &actor.workspace_id).await?;
    // Someone may have changed the password or removed the account just now.
    let changed = sqlx::query(
        "UPDATE local_accounts SET password_hash = $3
         WHERE person_id = $1 AND password_hash IS NOT DISTINCT FROM $2",
    )
    .bind(&own.person_id)
    .bind(&own.password_hash)
    .bind(&password_hash)
    .execute(&mut *transaction)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::conflict(
            "changed_by_someone_else",
            "The password was changed at the same time",
            "Sign in again",
        ));
    }
    delete_link(&mut transaction, &own.person_id).await?;
    end_sessions(
        &mut transaction,
        &actor.workspace_id,
        key,
        Some(&actor.token_id),
    )
    .await?;
    audit::record(&mut transaction, &actor, "password.changed", key, json!({})).await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT.into_response())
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
