//! What a browser does at Hub and comes back with: signing in.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use super::{
    Hub, HubOrganisation,
    access::{find_known, save_link},
    find_organisation,
    openid::{self, Secrets, Who},
    outgoing::Failure,
};
use crate::{
    accounts::{self, Permissions},
    audit,
    auth::{self, Actor},
    domain::{Key, Name},
    error::ApiError,
    http::Body,
    id, people,
    server::Product,
    sign_in::{self, Account, RETURN_PATH, SignIn},
};

const FLOW_MINUTES: i32 = 15;
const MOST_FLOWS: i64 = 10_000;
/// Where someone lands who sent no page to go back to.
const START_PAGE: &str = "/";

pub(super) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/hub/sign-in", post(start))
        .route("/hub/finish", post(finish))
        .route("/sign-in-links/use", post(use_link))
}

/// What one browser is in the middle of while it is at another site: at Hub for a
/// product, or at GitHub for Hub. The `purpose` keeps those apart.
#[derive(sqlx::FromRow)]
pub struct Flow {
    /// For PKCE.
    pub verifier: String,
    /// What the purpose needs when the browser is back: the nonce for Hub.
    pub nonce: String,
    pub return_to: String,
}

/// The purpose of signing in to a product.
const AT_HUB: &str = "hub";

fn flow_hash(purpose: &str, state: &str) -> Vec<u8> {
    auth::hash(&format!("{purpose} {state}"))
}

impl Flow {
    /// Returns the cookie for this browser. Another tab of the same browser keeps
    /// working, so an existing cookie stays.
    pub async fn save(
        &self,
        pool: &PgPool,
        sign_in: &SignIn,
        headers: &HeaderMap,
        purpose: &str,
        state: &str,
    ) -> Result<HeaderValue, ApiError> {
        let browser = match sign_in.flow(headers) {
            Some(secret) if auth::is_secret(secret) => secret.to_owned(),
            _ => auth::new_secret()?,
        };
        // Anyone can start one, so there is an end to how many are kept.
        sqlx::query(
            "DELETE FROM sign_in_flows WHERE expires_at < now() OR hash IN
                (SELECT hash FROM sign_in_flows ORDER BY expires_at DESC OFFSET $1)",
        )
        .bind(MOST_FLOWS)
        .execute(pool)
        .await?;
        sqlx::query(
            "INSERT INTO sign_in_flows (hash, browser_hash, verifier, nonce, return_to, expires_at)
             VALUES ($1, $2, $3, $4, $5, now() + make_interval(mins => $6))",
        )
        .bind(flow_hash(purpose, state))
        .bind(auth::hash(&browser))
        .bind(&self.verifier)
        .bind(&self.nonce)
        .bind(&self.return_to)
        .bind(FLOW_MINUTES)
        .execute(pool)
        .await?;
        sign_in.flow_cookie(&browser, FLOW_MINUTES)
    }

    /// Only the browser that started it finds it, and only with the state. It works
    /// once, also when the rest fails.
    /// The inner error is the answer when there is nothing to finish.
    pub async fn take(
        pool: &PgPool,
        sign_in: &SignIn,
        headers: &HeaderMap,
        purpose: &str,
        state: &str,
    ) -> Result<Result<Self, Response>, ApiError> {
        let browser = sign_in.flow(headers).unwrap_or_default();
        let found = sqlx::query_as(
            "DELETE FROM sign_in_flows
             WHERE hash = $1 AND browser_hash = $2 AND expires_at > now()
             RETURNING verifier, nonce, return_to",
        )
        .bind(flow_hash(purpose, state))
        .bind(auth::hash(browser))
        .fetch_optional(pool)
        .await?;
        match found {
            Some(flow) => Ok(Ok(flow)),
            None => sign_in.count_wrong(b"flow").map(Err).ok_or_else(|| {
                ApiError::invalid(
                    "This took too long, or it started in another browser",
                    "Start again",
                )
            }),
        }
    }
}

impl Flow {
    /// Only a page of this product, so that signing in never sends someone elsewhere.
    /// Browsers read a backslash as a slash, and skip tabs and new lines.
    pub fn check_page(page: Option<String>) -> Result<String, ApiError> {
        let Some(page) = page else {
            return Ok(START_PAGE.to_owned());
        };
        let is_own = page.len() <= 2000
            && page.starts_with('/')
            && !page.starts_with("//")
            && !page.contains(|c: char| c == '\\' || c.is_control());
        if is_own {
            Ok(page)
        } else {
            Err(ApiError::invalid(
                "The page to go back to is not a page of this product",
                "Send a path that starts with one slash, or leave out return_to",
            ))
        }
    }
}

fn redirect(url: &str, cookie: HeaderValue) -> Response {
    let body = Json(json!({ "redirect": url }));
    ([(header::SET_COOKIE, cookie)], body).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    /// A path in this product.
    return_to: Option<String>,
}

async fn start(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<Start>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let flow = Flow {
        return_to: Flow::check_page(asked.return_to)?,
        verifier: auth::new_secret()?,
        nonce: auth::new_secret()?,
    };
    let state = auth::new_secret()?;
    let redirect_uri = format!("{}{RETURN_PATH}", sign_in.address(&headers)?);
    let secrets = Secrets {
        state: state.clone(),
        nonce: &flow.nonce,
        verifier: &flow.verifier,
    };
    // Before anything is kept, so that a Hub that is down leaves nothing behind.
    let url = openid::sign_in_url(Hub::of(&sign_in)?, redirect_uri, secrets)
        .await
        .map_err(Failure::into_error)?;
    let cookie = flow.save(&pool, &sign_in, &headers, AT_HUB, &state).await?;
    Ok(redirect(&url, cookie))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finish {
    state: String,
    code: String,
}

/// The page [`RETURN_PATH`] calls this with what was in its address. The cookies do
/// not come along when a browser arrives from another site, but they do with a call
/// from our own page.
async fn finish(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<Finish>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let flow = match Flow::take(&pool, &sign_in, &headers, AT_HUB, &asked.state).await? {
        Ok(flow) => flow,
        Err(refusal) => return Ok(refusal),
    };
    let redirect_uri = format!("{}{RETURN_PATH}", sign_in.address(&headers)?);
    let (nonce, verifier) = (&flow.nonce, &flow.verifier);
    let hub = Hub::of(&sign_in)?;
    let who = openid::who_is(hub, redirect_uri, nonce, verifier, &asked.code)
        .await
        .map_err(Failure::into_error)?;
    let organisation_id = local_organisation(&pool, sign_in.product, &who).await?;
    // Before the session, so that it has the role of now, and what they see first has the
    // workspaces of now. It does not wait long.
    super::refresh(pool.clone(), sign_in.clone()).await;
    if !has_roles(&pool, &organisation_id).await? {
        // The copy that was running may have started before this organisation was here.
        super::refresh(pool.clone(), sign_in.clone()).await;
    }
    let (actor, secret) = sign_in_as(&pool, &sign_in, &who, organisation_id).await?;
    let session = sign_in::session_body(&pool, &sign_in, &actor).await?;
    let body = json!({ "result": "signed_in", "return_to": flow.return_to, "session": session });
    let mut response = Json(body).into_response();
    // Always a new session, so that nobody can prepare one for someone else.
    sign_in.add_session_cookie(&mut response, &secret)?;
    Ok(response)
}

/// Whether Hub said what the roles of this organisation are.
async fn has_roles(
    database: impl sqlx::PgExecutor<'_>,
    organisation_id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM hub_organisations
         WHERE organisation_id = $1 AND has_roles)",
    )
    .bind(organisation_id)
    .fetch_one(database)
    .await
}

/// Someone new here, who may be somebody else than a person with the same key.
pub(super) async fn add_account(
    connection: &mut PgConnection,
    organisation_id: &str,
    who: &Who,
    permissions: &Permissions,
) -> Result<(String, String), ApiError> {
    let wanted = Key::parse("person", &who.login)
        .map_err(|invalid| Failure::unexpected(invalid).into_error())?;
    let name = Name::shortened(&who.name, &wanted);
    let (person_id, key) =
        people::add_with_free_key(connection, organisation_id, &wanted, &name).await?;
    sqlx::query("INSERT INTO local_accounts (person_id, permissions) VALUES ($1, $2)")
        .bind(&person_id)
        .bind(permissions)
        .execute(connection)
        .await?;
    Ok((person_id, key))
}

fn no_access() -> ApiError {
    ApiError::forbidden(
        "no_access",
        "You have no access to this product",
        "Ask someone who manages accounts here to give you access",
    )
}

/// The organisation here for the one in Hub, made at the first sign-in from it. An organisation
/// with the same name is never taken over, because anybody can choose a name in Hub.
pub(super) async fn local_organisation(
    pool: &PgPool,
    product: &Product,
    who: &Who,
) -> Result<String, ApiError> {
    if let Some(found) = find_organisation(pool, &who.organisation_id).await? {
        return Ok(found.organisation_id);
    }
    let mut transaction = pool.begin().await?;
    // Of two people who do this at once, the second waits here and finds it.
    sqlx::query("LOCK TABLE hub_organisations IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *transaction)
        .await?;
    if let Some(found) = find_organisation(&mut *transaction, &who.organisation_id).await? {
        return Ok(found.organisation_id);
    }
    let organisation_id = add_organisation(&mut transaction, who.organisation.trim()).await?;
    // Everything but who gets in and who is here.
    let everyone: Vec<&str> = product
        .permissions
        .iter()
        .copied()
        .filter(|permission| ![accounts::MANAGE, "people:write"].contains(permission))
        .collect();
    sqlx::query(
        "INSERT INTO hub_organisations (hub_organisation_id, organisation_id, everyone_permissions)
         VALUES ($1, $2, $3)",
    )
    .bind(&who.organisation_id)
    .bind(&organisation_id)
    .bind((!everyone.is_empty()).then_some(everyone))
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(organisation_id)
}

/// A new one, with a number after the name when the name is taken.
async fn add_organisation(connection: &mut PgConnection, name: &str) -> Result<String, ApiError> {
    let organisation_id = id::new("org");
    for number in 1..10_000 {
        let name = match number {
            1 => name.to_owned(),
            _ => format!("{name} {number}"),
        };
        let added = sqlx::query(
            "INSERT INTO organisations (id, name) VALUES ($1, $2) ON CONFLICT (name) DO NOTHING",
        )
        .bind(&organisation_id)
        .bind(&name)
        .execute(&mut *connection)
        .await?;
        if added.rows_affected() == 1 {
            return Ok(organisation_id);
        }
    }
    Err(ApiError::internal("no free name for an organisation"))
}

/// A new session for whoever Hub says this is.
///
/// Once the roles of Hub are here, everybody of the organisation gets in, with what their
/// role allows. Before that, someone known keeps their permissions.
async fn sign_in_as(
    pool: &PgPool,
    sign_in: &SignIn,
    who: &Who,
    organisation_id: String,
) -> Result<(Actor, String), ApiError> {
    let mut transaction = pool.begin().await?;
    // Of two sign-ins of one new person, the second waits here and finds them. No copy
    // of the roles changes anything in between either.
    accounts::lock(&mut transaction, &organisation_id).await?;
    let has_roles = has_roles(&mut *transaction, &organisation_id).await?;
    let of_role = if has_roles {
        Some(permissions_of_role(&mut transaction, sign_in.product, &organisation_id, who).await?)
    } else {
        None
    };
    let (account, key, added) = match find_known(&mut transaction, &who.subject).await? {
        Some(known) => {
            if known.is_blocked || known.organisation_id != organisation_id {
                return Err(no_access());
            }
            let permissions = match of_role {
                Some(permissions) => {
                    sqlx::query(
                        "INSERT INTO local_accounts (person_id, permissions) VALUES ($1, $2)
                         ON CONFLICT (person_id) DO UPDATE SET permissions = excluded.permissions",
                    )
                    .bind(&known.person_id)
                    .bind(&permissions)
                    .execute(&mut *transaction)
                    .await?;
                    permissions
                }
                None if known.has_account => known.permissions,
                None => return Err(no_access()),
            };
            let account = Account {
                person_id: known.person_id,
                organisation_id,
                permissions,
            };
            (account, known.key, !known.has_account)
        }
        None => {
            let permissions = match of_role {
                Some(permissions) => permissions,
                // Read now that nobody else can change it.
                None => find_organisation(&mut *transaction, &who.organisation_id)
                    .await?
                    .and_then(|found| permissions_of_new(&found, who))
                    .ok_or_else(no_access)?,
            };
            let (person_id, key) =
                add_account(&mut transaction, &organisation_id, who, &permissions).await?;
            save_link(&mut transaction, &person_id, &who.subject).await?;
            let account = Account {
                person_id,
                organisation_id,
                permissions,
            };
            (account, key, true)
        }
    };
    let details =
        json!({ "permissions": accounts::to_names(&account.permissions), "as": who.login });
    let (actor, secret) = sign_in::start_session(&mut transaction, sign_in, account, &key).await?;
    if added {
        audit::record(&mut transaction, &actor, "account.made", &key, details).await?;
    }
    transaction.commit().await?;
    Ok((actor, secret))
}

/// An admin has all permissions, and a member all but managing accounts. The copy says
/// who is an admin, and not what Hub said at this sign-in, so that a later change counts.
pub(super) async fn permissions_of_role(
    connection: &mut PgConnection,
    product: &Product,
    organisation_id: &str,
    who: &Who,
) -> Result<Permissions, sqlx::Error> {
    let is_admin: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM organisation_admins
         WHERE organisation_id = $1 AND subject = $2)",
    )
    .bind(organisation_id)
    .bind(&who.subject)
    .fetch_one(connection)
    .await?;
    if is_admin {
        return Ok(None);
    }
    Ok(Some(
        product
            .permissions
            .iter()
            .filter(|permission| **permission != accounts::MANAGE)
            .map(|permission| (*permission).to_owned())
            .collect(),
    ))
}

/// What someone who is not known here gets before the roles are here, or nothing when
/// they do not get in by themselves. An administrator of their organisation has all
/// permissions, because nobody else here could give them any.
pub(super) fn permissions_of_new(found: &HubOrganisation, who: &Who) -> Option<Permissions> {
    if who.admin {
        Some(None)
    } else {
        found.everyone_permissions.clone().map(Some)
    }
}

/// Someone with all permissions, and their key.
async fn find_administrator(
    connection: &mut PgConnection,
    person_id: &str,
) -> Result<Option<(Account, String)>, sqlx::Error> {
    let organisation_id: String =
        sqlx::query_scalar("SELECT organisation_id FROM people WHERE id = $1")
            .bind(person_id)
            .fetch_one(&mut *connection)
            .await?;
    accounts::lock(connection, &organisation_id).await?;
    let key: Option<String> = sqlx::query_scalar(
        "SELECT p.key FROM people p JOIN local_accounts a ON a.person_id = p.id
         WHERE p.id = $1 AND a.permissions IS NULL",
    )
    .bind(person_id)
    .fetch_optional(connection)
    .await?;
    let account = Account {
        person_id: person_id.to_owned(),
        organisation_id,
        permissions: None,
    };
    Ok(key.map(|key| (account, key)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UseLink {
    secret: String,
}

/// The link that the command `sign-in` printed, for when Hub is lost.
async fn use_link(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(asked): Body<UseLink>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let mut transaction = pool.begin().await?;
    // Of two uses at once, only one finds it.
    let person_id: Option<String> = sqlx::query_scalar(
        "DELETE FROM sign_in_links WHERE hash = $1 AND expires_at > now() RETURNING person_id",
    )
    .bind(auth::hash(&asked.secret))
    .fetch_optional(&mut *transaction)
    .await?;
    let found = match person_id {
        Some(person_id) => find_administrator(&mut transaction, &person_id).await?,
        None => None,
    };
    let Some((account, key)) = found else {
        // One answer for every link that does not work, so that it tells nothing.
        return sign_in.count_wrong(b"link").map_or_else(
            || {
                Err(ApiError::not_found(
                    "This link does not work",
                    "It may be used or too old. Make a new one with the command sign-in.",
                ))
            },
            Ok,
        );
    };
    let (actor, secret) = sign_in::start_session(&mut transaction, &sign_in, account, &key).await?;
    audit::record(
        &mut transaction,
        &actor,
        "sign_in_link.used",
        &key,
        json!({}),
    )
    .await?;
    transaction.commit().await?;
    sign_in::signed_in(&pool, &sign_in, StatusCode::OK, &actor, &secret).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_back_only_to_a_page_of_this_product() {
        let check = |page: &str| Flow::check_page(Some(page.to_owned()));
        for page in ["/", "/projects/PAY?cycle=1", "/a//b"] {
            assert_eq!(check(page).unwrap(), page);
        }
        for page in [
            "",
            "projects",
            "//evil.example",
            "/\\evil.example",
            "/\t/evil.example",
            "https://evil.example",
            "javascript:alert(1)",
        ] {
            assert!(check(page).is_err(), "{page:?}");
        }
        assert_eq!(Flow::check_page(None).unwrap(), "/");
    }
}
