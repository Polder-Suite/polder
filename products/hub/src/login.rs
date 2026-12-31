//! The first account, signing in with a password and changing it. Only Hub has these.

use std::{sync::Arc, time::Instant};

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use polder_core::{
    accounts::{end_sessions, lock},
    audit,
    auth::Actor,
    error::ApiError,
    http::{Body, check_key, check_name},
    password, people,
    sign_in::{self, Account, Login, SignIn},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::links::delete_link;

/// A `PUT`, because a fast hash of a `POST` with an `Idempotency-Key` is stored, which would
/// make a password easy to guess.
pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/session/password", put(change_password))
}

/// Setup and login need no token.
pub(crate) fn public_routes() -> Router<PgPool> {
    Router::new()
        .route("/setup", get(get_setup).post(set_up))
        .route("/sign-up", post(sign_up))
        .route("/session", post(log_in))
}

async fn get_setup(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
) -> Result<Json<Value>, ApiError> {
    let needed = sign_in.setup_needed(&pool).await?;
    let sign_up = sign_in.is_sign_up_allowed();
    let github = sign_in.github().is_some();
    Ok(Json(
        json!({ "needed": needed, "sign_up": sign_up, "github": github }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewAccount {
    code: String,
    workspace: String,
    key: String,
    name: String,
    password: String,
}

async fn set_up(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(new): Body<NewAccount>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    if !sign_in.setup_needed(&pool).await? {
        return Err(already_set_up());
    }
    // The right code always works, so nobody can block setup with wrong ones.
    let is_right = sign_in.is_setup_code(&new.code);
    if !is_right.ok_or_else(ApiError::not_ready)? {
        return match sign_in.count_wrong(b"setup") {
            Some(refusal) => Ok(refusal),
            None => Err(ApiError::forbidden(
                "wrong_code",
                "The setup code is not right",
                "Copy the code from the log of the server. Every start makes a new one.",
            )),
        };
    }
    let workspace = check_name("workspace", &new.workspace)?;
    let name = check_name("name", &new.name)?;
    check_key("person", &new.key)?;
    password::check_length(&new.password)?;
    let password_hash = password::hash(new.password).await?;

    let mut transaction = pool.begin().await?;
    // Of two people who do this at once, the second waits here and is refused.
    sqlx::query("LOCK TABLE local_accounts IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *transaction)
        .await?;
    let done: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM local_accounts)")
        .fetch_one(&mut *transaction)
        .await?;
    if done {
        return Err(already_set_up());
    }
    // It can exist already, because the `token` command makes it too.
    let workspace_id = people::ensure_workspace(&mut transaction, workspace).await?;
    let first = First {
        workspace_id,
        workspace,
        key: &new.key,
        name,
        password_hash: Some(password_hash),
    };
    let (actor, secret) =
        add_administrator(&mut transaction, &sign_in, first, "setup.done").await?;
    transaction.commit().await?;
    sign_in::signed_in(&pool, &sign_in, StatusCode::CREATED, &actor, &secret).await
}

/// The first account of a workspace, with all permissions.
pub(crate) struct First<'a> {
    pub workspace_id: String,
    pub workspace: &'a str,
    pub key: &'a str,
    pub name: &'a str,
    /// Empty for someone who signs in with GitHub.
    pub password_hash: Option<String>,
}

/// Makes the account and signs them in.
pub(crate) async fn add_administrator(
    connection: &mut PgConnection,
    sign_in: &SignIn,
    first: First<'_>,
    action: &str,
) -> Result<(Actor, String), ApiError> {
    // The person can exist already, because the `token` command makes people too.
    people::ensure_person(connection, &first.workspace_id, first.key).await?;
    let person_id: String = sqlx::query_scalar(
        "UPDATE people SET name = $3 WHERE workspace_id = $1 AND key = $2 RETURNING id",
    )
    .bind(&first.workspace_id)
    .bind(first.key)
    .bind(first.name)
    .fetch_one(&mut *connection)
    .await?;
    sqlx::query("INSERT INTO local_accounts (person_id, password_hash) VALUES ($1, $2)")
        .bind(&person_id)
        .bind(&first.password_hash)
        .execute(&mut *connection)
        .await?;
    let account = Account {
        person_id,
        workspace_id: first.workspace_id,
        permissions: None,
    };
    let (actor, secret) = sign_in::start_session(connection, sign_in, account, first.key).await?;
    let details = json!({ "workspace": first.workspace, "name": first.name });
    audit::record(connection, &actor, action, first.key, details).await?;
    Ok((actor, secret))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignUp {
    workspace: String,
    key: String,
    name: String,
    password: String,
}

/// A new person with a workspace of their own, when the server allows that.
async fn sign_up(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(new): Body<SignUp>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    if sign_in.github().is_some() {
        return Err(ApiError::forbidden(
            "use_github",
            "This Hub makes new accounts with GitHub",
            "Use Continue with GitHub",
        ));
    }
    if !sign_in.is_sign_up_allowed() {
        return Err(ApiError::forbidden(
            "sign_up_closed",
            "Making a new workspace is not possible on this Hub",
            "Ask someone who has an account to invite you",
        ));
    }
    let workspace = check_name("workspace", &new.workspace)?;
    let name = check_name("name", &new.name)?;
    check_key("person", &new.key)?;
    password::check_length(&new.password)?;
    // There is no address to count by, so this is one count for everybody. Also a try that
    // works counts, which limits how many workspaces can be made.
    if let Err(wait) = sign_in.limiter.try_now(b"sign-up", Instant::now()) {
        return Ok(sign_in::too_many_tries(wait));
    }
    // Before the password is hashed, which is a lot of work.
    let mut connection = pool.acquire().await?;
    check_free(&mut connection, workspace).await?;
    drop(connection);
    let password_hash = password::hash(new.password).await?;

    let mut transaction = pool.begin().await?;
    // Of two sign-ups with one name, the second waits here and is refused.
    sqlx::query("LOCK TABLE workspaces IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *transaction)
        .await?;
    check_free(&mut transaction, workspace).await?;
    let workspace_id = people::ensure_workspace(&mut transaction, workspace).await?;
    let first = First {
        workspace_id,
        workspace,
        key: &new.key,
        name,
        password_hash: Some(password_hash),
    };
    let (actor, secret) =
        add_administrator(&mut transaction, &sign_in, first, "signup.done").await?;
    transaction.commit().await?;
    sign_in::signed_in(&pool, &sign_in, StatusCode::CREATED, &actor, &secret).await
}

async fn check_free(connection: &mut PgConnection, workspace: &str) -> Result<(), ApiError> {
    let is_taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM workspaces WHERE lower(btrim(name)) = lower($1))",
    )
    .bind(workspace)
    .fetch_one(connection)
    .await?;
    if is_taken {
        return Err(ApiError::conflict(
            "workspace_taken",
            "There is a workspace with this name already",
            "Choose another name, or ask someone there to invite you",
        ));
    }
    Ok(())
}

async fn log_in(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    headers: HeaderMap,
    Body(login): Body<Login>,
) -> Result<Response, ApiError> {
    sign_in.check_same_origin(&headers)?;
    let found = match sign_in::check_password(&pool, &sign_in, &headers, login).await? {
        Ok(found) => found,
        Err(refusal) => return Ok(refusal),
    };

    let mut transaction = pool.begin().await?;
    // The password may have changed since it was checked. A change that comes
    // later waits for this, and then ends the new session too.
    let is_current = sqlx::query(
        "SELECT 1 FROM local_accounts a
         WHERE a.person_id = $1 AND a.password_hash = $2
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = a.person_id)
         FOR SHARE OF a",
    )
    .bind(&found.account.person_id)
    .bind(&found.password_hash)
    .fetch_optional(&mut *transaction)
    .await?
    .is_some();
    if !is_current {
        return Err(sign_in::wrong_login());
    }
    let (actor, secret) =
        sign_in::start_session(&mut transaction, &sign_in, found.account, &found.key).await?;
    transaction.commit().await?;
    sign_in::signed_in(&pool, &sign_in, StatusCode::OK, &actor, &secret).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewPassword {
    current_password: String,
    new_password: String,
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
    let (person_id, current_hash): (String, Option<String>) = sqlx::query_as(
        "SELECT a.person_id, a.password_hash FROM local_accounts a
         JOIN people p ON p.id = a.person_id WHERE p.workspace_id = $1 AND p.key = $2",
    )
    .bind(&actor.workspace_id)
    .bind(key)
    .fetch_one(&pool)
    .await?;
    // The same count as when this browser signs in again.
    let guess_key = sign_in::browser_guess_key(&actor.token_id);
    if let Err(wait) = sign_in.limiter.try_now(&guess_key, Instant::now()) {
        return Ok(sign_in::too_many_tries(wait));
    }
    if !password::matches(new.current_password, current_hash.clone()).await? {
        // Not a 401, because the session itself is fine.
        return Err(ApiError::forbidden(
            "wrong_password",
            "The current password is not right",
            "Try again, or ask someone who manages accounts for a link to choose a new one",
        ));
    }
    sign_in.limiter.give_back(&guess_key);
    let password_hash = password::hash(new.new_password).await?;

    let mut transaction = pool.begin().await?;
    lock(&mut transaction, &actor.workspace_id).await?;
    // Someone may have changed the password, removed the account or blocked them just now.
    let changed = sqlx::query(
        "UPDATE local_accounts a SET password_hash = $3
         WHERE a.person_id = $1 AND a.password_hash = $2
           AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = a.person_id)",
    )
    .bind(&person_id)
    .bind(&current_hash)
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
    delete_link(&mut transaction, &person_id).await?;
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

fn already_set_up() -> ApiError {
    ApiError::conflict(
        "already_set_up",
        "There is nothing to set up",
        "Sign in, or sign up when this Hub allows that",
    )
}
