//! The products that use this Hub: approving, listing and removing them.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use openidconnect::{PkceCodeChallenge, PkceCodeVerifier, url::form_urlencoded};
use polder_core::{
    accounts, audit,
    auth::{self, Actor},
    config::{is_protected, origin},
    error::ApiError,
    http::{Body, check_name},
    id,
    sign_in::{RETURN_PATH, SignIn},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::{keys, oauth};

/// Long enough for a browser to go back and a server to ask.
pub(crate) const CODE_SECONDS: i32 = 60;

#[derive(Serialize, sqlx::FromRow)]
struct Listed {
    id: String,
    name: String,
    address: String,
    /// When the person who asks last signed in there.
    last_sign_in_at: Option<DateTime<Utc>>,
    /// These three are only for administrators.
    approved_by: Option<String>,
    approved_at: Option<DateTime<Utc>>,
    last_contact_at: Option<DateTime<Utc>>,
}

pub(crate) async fn list(
    State(pool): State<PgPool>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    actor.require(crate::USE)?;
    let is_home = home(&pool).await?.as_ref() == Some(&actor.workspace_id);
    let can_connect = is_home && is_administrator(&pool, &actor).await?;
    // Every workspace sees the products, and only the home one who looks after them.
    let shows_more = is_home && actor.require("accounts:write").is_ok();
    let products: Vec<Listed> = sqlx::query_as(
        "SELECT h.id, h.name, h.address, u.last_sign_in_at,
            CASE WHEN $3 THEN a.name END AS approved_by,
            CASE WHEN $3 THEN h.approved_at END AS approved_at,
            CASE WHEN $3 THEN h.last_contact_at END AS last_contact_at
         FROM products h
         JOIN people a ON a.id = h.approved_by
         LEFT JOIN people p ON p.workspace_id = $1 AND p.key = $2
         LEFT JOIN product_people u ON u.product_id = h.id AND u.person_id = p.id
         WHERE h.removed_at IS NULL ORDER BY h.name, h.address",
    )
    .bind(&actor.workspace_id)
    .bind(&actor.person_key)
    .bind(shows_more)
    .fetch_all(&pool)
    .await?;
    Ok(Json(json!({
        "items": products,
        "next_cursor": null,
        "can_connect": can_connect,
    })))
}

/// The workspace of the first setup.
async fn home(pool: &PgPool) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT home_workspace_id FROM installation")
        .fetch_one(pool)
        .await
}

/// Whether this person has all permissions.
async fn is_administrator(pool: &PgPool, actor: &Actor) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM local_accounts a JOIN people p ON p.id = a.person_id
         WHERE p.workspace_id = $1 AND p.key = $2 AND a.permissions IS NULL)",
    )
    .bind(&actor.workspace_id)
    .bind(&actor.person_key)
    .fetch_one(pool)
    .await
}

/// The products are shared by all workspaces, so only the home one decides about them.
async fn require_home(pool: &PgPool, actor: &Actor) -> Result<(), ApiError> {
    if home(pool).await?.as_ref() == Some(&actor.workspace_id) {
        Ok(())
    } else {
        Err(ApiError::forbidden(
            "not_home_workspace",
            "Only the workspace that set up Polder Hub decides which products it has",
            "Ask an administrator of that workspace",
        ))
    }
}

/// The form of a PKCE challenge: SHA-256 in base64url without padding.
pub(crate) fn check_challenge(challenge: &str) -> Result<(), ApiError> {
    let is_valid = challenge.len() == 43
        && challenge
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    is_valid.then_some(()).ok_or_else(|| {
        ApiError::invalid("The challenge is not valid", "Start again from the product")
    })
}

/// Comes back unchanged, so any short text is fine.
pub(crate) fn check_echo(text: &str) -> Result<(), ApiError> {
    if (1..=500).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(())
    } else {
        Err(ApiError::invalid(
            "The state or nonce is missing or not valid",
            "Start again from the product",
        ))
    }
}

pub(crate) fn proves(verifier: String, challenge: &str) -> bool {
    let verifier = PkceCodeVerifier::new(verifier);
    // The library panics on a length outside the standard.
    (43..=128).contains(&verifier.secret().len())
        && PkceCodeChallenge::from_code_verifier_sha256(&verifier).as_str() == challenge
}

/// Where the browser goes with a code. Only ever the page of the product for this.
pub(crate) fn return_url(redirect_uri: &str, code: &str, state: &str) -> String {
    let query = form_urlencoded::Serializer::new(String::new())
        .append_pair("code", code)
        .append_pair("state", state)
        .finish();
    format!("{redirect_uri}?{query}")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Approve {
    name: String,
    address: String,
    state: String,
    challenge: String,
    /// For an address that is not encrypted.
    #[serde(default)]
    accept_http: bool,
}

/// An administrator lets a product use this Hub. A `PUT`, because the answer to a `POST`
/// can be stored, and this one holds a code.
pub(crate) async fn approve(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    headers: HeaderMap,
    Body(new): Body<Approve>,
) -> Result<Json<Value>, ApiError> {
    actor.require_session("Only a person who is signed in can approve a product")?;
    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    manager.require_all()?;
    require_home(&pool, &actor).await?;
    let name = check_name("name", &new.name)?;
    // What the page showed is an address like any other, so it must be exactly that.
    let address = origin(&new.address).filter(|address| *address == new.address);
    let address = address.ok_or_else(|| {
        ApiError::invalid(
            "The address of the product is not valid",
            "Start again from the product",
        )
    })?;
    if address == sign_in.address(&headers)? {
        return Err(ApiError::invalid(
            "That is the address of Polder Hub itself",
            "Start from the product that you want to connect",
        ));
    }
    if !new.accept_http && !is_protected(&address) {
        return Err(ApiError::conflict(
            "not_encrypted",
            "The connection to that address is not encrypted",
            "Use https. On a network that you trust you can send \"accept_http\": true.",
        ));
    }
    check_challenge(&new.challenge)?;
    check_echo(&new.state)?;
    let code = auth::new_secret()?;
    sqlx::query("DELETE FROM approvals WHERE expires_at < now()")
        .execute(&mut *transaction)
        .await?;
    sqlx::query(
        "INSERT INTO approvals (hash, person_id, name, address, challenge, expires_at)
         VALUES ($1, $2, $3, $4, $5, now() + make_interval(secs => $6))",
    )
    .bind(auth::hash(&code))
    .bind(&manager.person_id)
    .bind(name)
    .bind(&address)
    .bind(&new.challenge)
    .bind(CODE_SECONDS)
    .execute(&mut *transaction)
    .await?;
    let details = json!({ "name": name });
    audit::record(
        &mut transaction,
        &actor,
        "product.approved",
        &address,
        details,
    )
    .await?;
    transaction.commit().await?;
    let redirect_uri = format!("{address}{RETURN_PATH}");
    let url = return_url(&redirect_uri, &code, &new.state);
    Ok(Json(json!({ "redirect": url })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Connect {
    code: String,
    verifier: String,
    /// Where the product says it is, which must be what was approved.
    address: String,
}

#[derive(sqlx::FromRow)]
struct Approval {
    person_id: String,
    name: String,
    address: String,
    challenge: String,
    is_fresh: bool,
}

#[derive(sqlx::FromRow)]
struct Approver {
    workspace_id: String,
    workspace: String,
    key: String,
    name: String,
}

/// The server of the product exchanges the code for its own secret.
pub(crate) async fn connect(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    Body(asked): Body<Connect>,
) -> Result<Response, ApiError> {
    // On its own, so that a code works once, also when the rest is wrong.
    let approval: Option<Approval> = sqlx::query_as(
        "DELETE FROM approvals WHERE hash = $1
         RETURNING person_id, name, address, challenge, expires_at > now() AS is_fresh",
    )
    .bind(auth::hash(&asked.code))
    .fetch_optional(&pool)
    .await?;
    let approval = approval.filter(|approval| {
        approval.is_fresh
            && approval.address == asked.address
            && proves(asked.verifier, &approval.challenge)
    });
    let Some(approval) = approval else {
        return refused(&sign_in);
    };
    let mut transaction = pool.begin().await?;
    // They may have lost their rights in the meantime.
    let approver: Option<Approver> = sqlx::query_as(
        "SELECT w.id AS workspace_id, w.name AS workspace, p.key, p.name
         FROM people p
         JOIN local_accounts a ON a.person_id = p.id
         JOIN workspaces w ON w.id = p.workspace_id
         WHERE p.id = $1 AND a.permissions IS NULL
           AND w.id = (SELECT home_workspace_id FROM installation)
         FOR SHARE OF a",
    )
    .bind(&approval.person_id)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(approver) = approver else {
        return refused(&sign_in);
    };
    // A product that comes back keeps its id. Its old secret stops working.
    let secret = auth::new_secret()?;
    let product_id: String = sqlx::query_scalar(
        "INSERT INTO products (id, workspace_id, name, address, secret_hash, approved_by)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (workspace_id, address) DO UPDATE
         SET name = excluded.name, secret_hash = excluded.secret_hash,
             approved_by = excluded.approved_by, approved_at = now(), last_contact_at = now(),
             removed_at = NULL
         RETURNING id",
    )
    .bind(id::new("prd"))
    .bind(&approver.workspace_id)
    .bind(&approval.name)
    .bind(&approval.address)
    .bind(auth::hash(&secret))
    .bind(&approval.person_id)
    .fetch_one(&mut *transaction)
    .await?;
    sqlx::query(
        "INSERT INTO product_people (product_id, person_id) VALUES ($1, $2)
         ON CONFLICT (product_id, person_id) DO UPDATE SET last_sign_in_at = now()",
    )
    .bind(&product_id)
    .bind(&approval.person_id)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(Json(json!({
        "hub_id": oauth::installation(&pool).await?,
        // The product trusts no other keys from now on.
        "keys": keys::public(&pool).await?,
        "client_id": product_id,
        "client_secret": secret,
        "workspace": approver.workspace,
        "workspace_id": approver.workspace_id,
        "person": {
            "subject": approval.person_id,
            "key": approver.key,
            "name": approver.name,
        },
    }))
    .into_response())
}

/// One answer for everything that does not work, so that it tells nothing.
fn refused(sign_in: &SignIn) -> Result<Response, ApiError> {
    sign_in.count_wrong(b"product").map_or_else(
        || {
            Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "not_connected",
                "This Hub does not know the product, or the code is used or too old",
                "Connect the product again from its settings",
            ))
        },
        Ok,
    )
}

/// The product with this secret, and notes that it was here.
async fn find(pool: &PgPool, headers: &HeaderMap) -> Result<Option<String>, sqlx::Error> {
    let secret = auth::bearer(headers).unwrap_or_default();
    sqlx::query_scalar(
        "UPDATE products SET last_contact_at = now() WHERE secret_hash = $1 RETURNING id",
    )
    .bind(auth::hash(secret))
    .fetch_optional(pool)
    .await
}

#[derive(Serialize, sqlx::FromRow)]
struct Person {
    subject: String,
    key: String,
    name: String,
    workspace_id: String,
    blocked: bool,
}

/// For the server of a product, so that someone there can give people access and see who
/// was blocked. Never more than these fields.
pub(crate) async fn people(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if find(&pool, &headers).await?.is_none() {
        return refused(&sign_in);
    };
    let people: Vec<Person> = sqlx::query_as(
        "SELECT p.id AS subject, p.key, p.name, p.workspace_id,
            b.person_id IS NOT NULL AS blocked
         FROM people p
         LEFT JOIN blocked_people b ON b.person_id = p.id
         ORDER BY p.name, p.key",
    )
    .fetch_all(&pool)
    .await?;
    let hub_id = oauth::installation(&pool).await?;
    Ok(Json(json!({ "hub_id": hub_id, "people": people })).into_response())
}

#[derive(sqlx::FromRow)]
struct Visit {
    key: String,
    product: String,
    last_sign_in_at: DateTime<Utc>,
}

/// In which products people were seen.
pub(crate) async fn visitors(
    State(pool): State<PgPool>,
    actor: Actor,
) -> Result<Json<Value>, ApiError> {
    actor.require("accounts:write")?;
    let visits: Vec<Visit> = sqlx::query_as(
        "SELECT p.key, h.name AS product, u.last_sign_in_at
         FROM product_people u
         JOIN people p ON p.id = u.person_id
         JOIN products h ON h.id = u.product_id
         WHERE p.workspace_id = $1 AND h.removed_at IS NULL
         ORDER BY p.key, h.name, h.address",
    )
    .bind(&actor.workspace_id)
    .fetch_all(&pool)
    .await?;
    let mut items: Vec<Value> = Vec::new();
    for visits in visits.chunk_by(|a, b| a.key == b.key) {
        let products: Vec<Value> = visits
            .iter()
            .map(|visit| json!({ "name": visit.product, "last_sign_in_at": visit.last_sign_in_at }))
            .collect();
        items.push(json!({ "key": visits[0].key, "products": products }));
    }
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

/// From now on this Hub answers nothing that the product asks.
pub(crate) async fn remove(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    actor.require_session("Only a person who is signed in can remove a product")?;
    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    manager.require_all()?;
    require_home(&pool, &actor).await?;
    let removed: Option<(String, String)> = sqlx::query_as(
        "UPDATE products SET removed_at = now(), secret_hash = NULL
         WHERE id = $1 AND workspace_id = $2 AND removed_at IS NULL RETURNING name, address",
    )
    .bind(&id)
    .bind(&actor.workspace_id)
    .fetch_optional(&mut *transaction)
    .await?;
    let (name, address) = removed.ok_or_else(|| {
        ApiError::not_found(
            format!("There is no product {id:?}"),
            "Look up the id with GET /v1/products",
        )
    })?;
    let details = json!({ "name": name });
    audit::record(
        &mut transaction,
        &actor,
        "product.removed",
        &address,
        details,
    )
    .await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_challenge_belongs_to_one_verifier() {
        // The example of RFC 7636.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(check_challenge(challenge).is_ok());
        assert!(proves(verifier.to_owned(), challenge));
        assert!(!proves(verifier.replace('d', "e"), challenge));
        assert!(!proves(String::new(), challenge));
        assert!(!proves("a".repeat(1000), challenge));
        // As with the method `plain`, where the challenge is the verifier itself.
        assert!(!proves(challenge.to_owned(), challenge));
        assert!(check_challenge("short").is_err());
    }
}
