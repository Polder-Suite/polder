//! Connecting Hub, and who gets in with it.

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, put},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use super::{Connection, NAME, flow, outgoing::check_address};
use crate::{
    accounts::{self, MANAGE},
    audit,
    auth::Actor,
    error::ApiError,
    http::Body,
    sign_in::SignIn,
};

pub(super) fn routes() -> Router<PgPool> {
    Router::new()
        .route("/hub", get(show).delete(disconnect))
        .route("/hub/connect", put(connect))
        .route("/hub/everyone", put(set_everyone))
}

/// Without the client secret.
#[derive(Serialize, sqlx::FromRow)]
struct Shown {
    address: String,
    everyone_permissions: Option<Vec<String>>,
    connected_at: DateTime<Utc>,
    /// Until this has a value, passwords work for everybody.
    confirmed_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
struct Listed {
    name: String,
    has_password: bool,
    is_linked: bool,
}

/// For the settings page.
async fn show(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    actor.refuse_agent()?;
    actor.person()?;
    actor.require(MANAGE)?;
    let connection: Option<Shown> = sqlx::query_as(
        "SELECT address, everyone_permissions, connected_at, confirmed_at FROM hub_connection",
    )
    .fetch_optional(&pool)
    .await?;
    let people: Vec<Listed> = sqlx::query_as(
        "SELECT p.name, a.password_hash IS NOT NULL AS has_password,
            EXISTS (SELECT 1 FROM linked_people l
                WHERE l.person_id = p.id AND l.issuer = $2 AND l.removed_at IS NULL) AS is_linked
         FROM local_accounts a JOIN people p ON p.id = a.person_id
         WHERE p.workspace_id = $1 ORDER BY p.name",
    )
    .bind(&actor.workspace_id)
    .bind(connection.as_ref().map(|connection| &connection.address))
    .fetch_all(&pool)
    .await?;
    let names = |wanted: fn(&Listed) -> bool| -> Vec<&String> {
        let wanted = people.iter().filter(|person| wanted(person));
        wanted.map(|person| &person.name).collect()
    };
    Ok(Json(json!({
        "connection": connection,
        // They still have to show once who they are in Hub.
        "not_linked": names(|person| !person.is_linked),
        // They cannot sign in anymore when Hub is disconnected.
        "without_password": names(|person| !person.has_password),
    })))
}

/// Someone must be able to get in when Hub does not work.
async fn require_password(connection: &mut PgConnection) -> Result<(), ApiError> {
    let has_one: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM local_accounts
         WHERE permissions IS NULL AND password_hash IS NOT NULL)",
    )
    .fetch_one(connection)
    .await?;
    if has_one {
        return Ok(());
    }
    Err(ApiError::conflict(
        "nobody_gets_in",
        "Nobody with all permissions has a password for this product",
        "Choose a password for yourself first, in the menu under your initials",
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connect {
    address: String,
    /// For an address that is not encrypted.
    #[serde(default)]
    accept_http: bool,
}

/// Nothing is saved until an administrator of Hub approved it. A `PUT`, because the
/// answer to a `POST` can be stored.
async fn connect(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    headers: HeaderMap,
    Body(new): Body<Connect>,
) -> Result<Response, ApiError> {
    actor.require_session("Only a person who is signed in can connect Polder Hub")?;
    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    manager.require_all()?;
    let address = check_address(&new.address, new.accept_http)?;
    check_connection(&mut transaction, &address).await?;
    transaction.commit().await?;
    flow::connect(&pool, &sign_in, &headers, &address, actor.token_id).await
}

async fn check_connection(connection: &mut PgConnection, address: &str) -> Result<(), ApiError> {
    require_password(connection).await?;
    let workspaces: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT p.workspace_id) FROM local_accounts a
         JOIN people p ON p.id = a.person_id",
    )
    .fetch_one(&mut *connection)
    .await?;
    if workspaces > 1 {
        return Err(ApiError::conflict(
            "several_workspaces",
            "This product has several workspaces, and Polder Hub would mix them up",
            "Use a product with one workspace",
        ));
    }
    // The same one again is fine, for when it was removed in Hub.
    let current = Connection::find(connection).await?;
    if current.is_some_and(|current| current.address != address) {
        return Err(ApiError::conflict(
            "already_connected",
            "This product is connected to another Polder Hub",
            "Disconnect that one first",
        ));
    }
    Ok(())
}

/// After an administrator of Hub approved it.
pub(super) async fn save(
    connection: &mut PgConnection,
    actor: &Actor,
    new: &Connection,
) -> Result<(), ApiError> {
    check_connection(connection, &new.address).await?;
    sqlx::query(
        "INSERT INTO hub_connection (address, client_id, client_secret) VALUES ($1, $2, $3)
         ON CONFLICT (only_one) DO UPDATE
         SET client_id = excluded.client_id, client_secret = excluded.client_secret",
    )
    .bind(&new.address)
    .bind(&new.client_id)
    .bind(&new.client_secret)
    .execute(&mut *connection)
    .await?;
    audit::record(connection, actor, "hub.connected", &new.address, json!({})).await?;
    Ok(())
}

/// Back to passwords only. The links stay, for when it is connected again. A token may do
/// this too, because that is the way in for whoever runs the server.
async fn disconnect(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
) -> Result<StatusCode, ApiError> {
    let (mut transaction, manager) =
        accounts::begin_managing(&pool, &actor, sign_in.product).await?;
    manager.require_all()?;
    let hub = Connection::require(&mut *transaction).await?;
    require_password(&mut transaction).await?;
    sqlx::raw_sql("DELETE FROM hub_connection; DELETE FROM sign_in_flows;")
        .execute(&mut *transaction)
        .await?;
    let details = json!({});
    audit::record(
        &mut transaction,
        &actor,
        "hub.disconnected",
        &hub.address,
        details,
    )
    .await?;
    transaction.commit().await?;
    // On its own, because this must also work when Hub is gone.
    tokio::spawn(async move { hub.say_goodbye().await });
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Everyone {
    /// `null` lets in only people who have an account or an invitation.
    permissions: Option<Vec<String>>,
}

async fn set_everyone(
    State(pool): State<PgPool>,
    Extension(sign_in): Extension<Arc<SignIn>>,
    actor: Actor,
    Body(new): Body<Everyone>,
) -> Result<StatusCode, ApiError> {
    actor.require_session("Only a person who is signed in can change who gets in")?;
    let (mut transaction, manager) = accounts::begin(&pool, &actor, sign_in.product).await?;
    manager.require_manage()?;
    let hub = Connection::require(&mut *transaction).await?;
    if let Some(names) = &new.permissions {
        // Always names, because "all" would make everybody an administrator.
        accounts::check_names(names, sign_in.product)?;
        manager.require_covers(&new.permissions)?;
    }
    sqlx::query("UPDATE hub_connection SET everyone_permissions = $1")
        .bind(&new.permissions)
        .execute(&mut *transaction)
        .await?;
    let details = json!({ "permissions": new.permissions, "with": NAME });
    audit::record(
        &mut transaction,
        &actor,
        "hub.everyone",
        &hub.address,
        details,
    )
    .await?;
    transaction.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
