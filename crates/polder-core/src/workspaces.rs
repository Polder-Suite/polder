//! Workspaces: places for work inside an organisation. Polder Hub owns them, and every
//! product keeps a copy that it never waits for.
//!
//! Product tables refer to the id here, together with the organisation. The API shows and
//! takes the key.

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{auth::Actor, error::ApiError, id, mcp::Tool};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Workspace {
    /// Only for product tables. The API never shows it.
    #[serde(skip)]
    pub id: String,
    pub key: String,
    pub name: String,
    pub archived: bool,
}

macro_rules! select_workspaces {
    () => {
        "SELECT id, key, name, archived_at IS NOT NULL AS archived FROM workspaces
         WHERE organisation_id = $1"
    };
}

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/workspaces", get(get_all))
}

/// Everybody in the organisation can list them.
async fn get_all(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    let mut connection = pool.acquire().await?;
    let items = list(&mut connection, &actor.organisation_id).await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

/// By name, also the archived ones.
pub async fn list(
    connection: &mut PgConnection,
    organisation_id: &str,
) -> Result<Vec<Workspace>, sqlx::Error> {
    sqlx::query_as(concat!(select_workspaces!(), " ORDER BY lower(name), key"))
        .bind(organisation_id)
        .fetch_all(connection)
        .await
}

/// The workspace with this key in this organisation.
pub async fn find(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<Workspace, ApiError> {
    sqlx::query_as(concat!(select_workspaces!(), " AND key = $2"))
        .bind(organisation_id)
        .bind(key)
        .fetch_optional(connection)
        .await?
        .ok_or_else(|| unknown(key))
}

/// For `?workspace=`: the id, or nothing for all workspaces. An unknown key is a mistake
/// and not an empty list.
pub async fn filter(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: Option<&str>,
) -> Result<Option<String>, ApiError> {
    Ok(match key {
        Some(key) => Some(find(connection, organisation_id, key).await?.id),
        None => None,
    })
}

/// The workspace for something new: the one that is asked, or else the only one that is
/// not archived.
pub async fn for_new(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: Option<&str>,
) -> Result<Workspace, ApiError> {
    if let Some(key) = key {
        let workspace = find(connection, organisation_id, key).await?;
        check_open(&workspace)?;
        return Ok(workspace);
    }
    let mut open = list(connection, organisation_id).await?;
    open.retain(|workspace| !workspace.archived);
    if open.len() > 1 {
        let keys: Vec<&str> = open
            .iter()
            .map(|workspace| workspace.key.as_str())
            .collect();
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "workspace_required",
            format!("Say which workspace this is for: {}", keys.join(", ")),
            "Send workspace with one of these keys",
        ));
    }
    open.pop().ok_or_else(|| {
        ApiError::conflict(
            "workspace_archived",
            "Every workspace here is archived",
            "Restore one in Polder Hub, or make a new one there",
        )
    })
}

/// For a change of the workspace of something that exists. Nothing when it is in that
/// workspace already. An agent cannot move things by itself.
pub async fn move_to(
    connection: &mut PgConnection,
    actor: &Actor,
    current_id: &str,
    key: &str,
) -> Result<Option<Workspace>, ApiError> {
    let workspace = find(connection, &actor.organisation_id, key).await?;
    if workspace.id == current_id {
        return Ok(None);
    }
    actor.refuse_agent()?;
    check_open(&workspace)?;
    Ok(Some(workspace))
}

/// Refuses something new in an archived workspace.
pub fn check_open(workspace: &Workspace) -> Result<(), ApiError> {
    if !workspace.archived {
        return Ok(());
    }
    Err(ApiError::conflict(
        "workspace_archived",
        format!("The workspace {} is archived", workspace.key),
        "Choose another workspace, or restore it in Polder Hub",
    ))
}

/// [`check_open`] for the id that a product table holds.
pub async fn check_open_id(
    connection: &mut PgConnection,
    organisation_id: &str,
    id: &str,
) -> Result<(), ApiError> {
    let workspace: Workspace = sqlx::query_as(concat!(select_workspaces!(), " AND id = $2"))
        .bind(organisation_id)
        .bind(id)
        .fetch_one(connection)
        .await?;
    check_open(&workspace)
}

fn unknown(key: &str) -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        "unknown_workspace",
        format!("There is no workspace {key:?}"),
        "Look up the keys with GET /v1/workspaces",
    )
}

/// The MCP tool of every product that lists them.
pub fn tool() -> Tool {
    Tool {
        name: "list_workspaces",
        description: "Which workspaces are there? Their keys are what the argument workspace \
                      of other tools takes.",
        input_schema: json!({ "type": "object", "properties": {} }),
        read_only: true,
    }
}

/// The answer of [`tool`].
pub async fn tool_answer(pool: &PgPool, actor: &Actor) -> Result<Value, ApiError> {
    let mut connection = pool.acquire().await?;
    let items: Vec<Value> = list(&mut connection, &actor.organisation_id)
        .await?
        .into_iter()
        .map(|workspace| {
            json!({
                "key": workspace.key,
                "archived": workspace.archived,
                // Someone typed the name.
                "outside_content": { "name": workspace.name },
            })
        })
        .collect();
    Ok(json!({ "items": items }))
}

/// One workspace as Hub tells it to a product.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct FromHub {
    pub id: String,
    /// The organisation in Hub.
    pub organisation_id: String,
    pub key: String,
    pub name: String,
    pub archived_at: Option<DateTime<Utc>>,
    pub version: i64,
}

/// Every workspace of every organisation, the oldest first. Only Hub calls this, for the
/// servers of the products.
pub async fn all_for_products(pool: &PgPool) -> Result<Vec<FromHub>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, organisation_id, key, name, archived_at, version FROM workspaces
         ORDER BY created_at, id",
    )
    .fetch_all(pool)
    .await
}

/// Copies what Hub said, with the oldest first. Workspaces are matched by their id in Hub,
/// and never by key or name. Nothing is ever removed, and an answer that is older than
/// what is here changes nothing. Returns how many changed.
pub(crate) async fn copy(pool: &PgPool, from_hub: &[FromHub]) -> Result<usize, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    // One copy at a time in this database, also with several servers.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('polder.workspaces'))")
        .execute(&mut *transaction)
        .await?;
    let mut changed = 0;
    for workspace in from_hub {
        if copy_one(&mut transaction, workspace).await? {
            changed += 1;
        }
    }
    transaction.commit().await?;
    Ok(changed)
}

async fn copy_one(connection: &mut PgConnection, from_hub: &FromHub) -> Result<bool, sqlx::Error> {
    let organisation: Option<String> = sqlx::query_scalar(
        "SELECT organisation_id FROM hub_organisations WHERE hub_organisation_id = $1",
    )
    .bind(&from_hub.organisation_id)
    .fetch_optional(&mut *connection)
    .await?;
    // Nobody from there signed in here yet.
    let Some(organisation) = organisation else {
        return Ok(false);
    };
    let is_known: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM workspaces WHERE hub_id = $1)")
            .bind(&from_hub.id)
            .fetch_one(&mut *connection)
            .await?;
    if is_known {
        let updated = sqlx::query(
            "UPDATE workspaces SET name = $3, archived_at = $4, version = $5
             WHERE hub_id = $1 AND organisation_id = $2 AND version < $5",
        )
        .bind(&from_hub.id)
        .bind(&organisation)
        .bind(&from_hub.name)
        .bind(from_hub.archived_at)
        .bind(from_hub.version)
        .execute(connection)
        .await?;
        return Ok(updated.rows_affected() > 0);
    }
    // The one that was made here before Hub was asked becomes the oldest one of Hub,
    // which comes first. What is in it stays in it.
    let ours: Option<String> = sqlx::query_scalar(
        "SELECT id FROM workspaces w WHERE organisation_id = $1 AND hub_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM workspaces l
                WHERE l.organisation_id = $1 AND l.hub_id IS NOT NULL)",
    )
    .bind(&organisation)
    .fetch_optional(&mut *connection)
    .await?;
    free_key(connection, &organisation, &from_hub.key, ours.as_deref()).await?;
    let statement = match ours {
        Some(_) => {
            "UPDATE workspaces SET key = $3, name = $4, hub_id = $5, archived_at = $6,
                 version = $7
             WHERE organisation_id = $2 AND id = $1"
        }
        None => {
            "INSERT INTO workspaces (id, organisation_id, key, name, hub_id, archived_at, version)
             VALUES ($1, $2, $3, $4, $5, $6, $7)"
        }
    };
    sqlx::query(statement)
        .bind(ours.unwrap_or_else(|| id::new("wsk")))
        .bind(&organisation)
        .bind(&from_hub.key)
        .bind(&from_hub.name)
        .bind(&from_hub.id)
        .bind(from_hub.archived_at)
        .bind(from_hub.version)
        .execute(connection)
        .await?;
    Ok(true)
}

/// When another workspace here holds the key, it gets one with a number. It keeps its id,
/// so everything in it stays in it.
async fn free_key(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
    except: Option<&str>,
) -> Result<(), sqlx::Error> {
    let holder: Option<String> = sqlx::query_scalar(
        "SELECT id FROM workspaces
         WHERE organisation_id = $1 AND key = $2 AND id IS DISTINCT FROM $3",
    )
    .bind(organisation_id)
    .bind(key)
    .bind(except)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(holder) = holder else {
        return Ok(());
    };
    // Room for the number within the longest key.
    let start: String = key.chars().take(58).collect();
    for number in 2..10_000 {
        let renamed = sqlx::query(
            "UPDATE workspaces SET key = $2 WHERE id = $1 AND NOT EXISTS
                (SELECT 1 FROM workspaces WHERE organisation_id = $3 AND key = $2)",
        )
        .bind(&holder)
        .bind(format!("{start}-{number}"))
        .bind(organisation_id)
        .execute(&mut *connection)
        .await?;
        if renamed.rows_affected() == 1 {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use chrono::TimeDelta;

    use super::*;

    /// Two organisations here that are known in Hub, each with its `general`.
    async fn product(pool: &PgPool) {
        sqlx::raw_sql(
            "INSERT INTO organisations (id, name) VALUES ('org_a', 'a'), ('org_b', 'b');
             INSERT INTO hub_organisations (hub_organisation_id, organisation_id)
                 VALUES ('hub_a', 'org_a'), ('hub_b', 'org_b');",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    fn from_hub(id: &str, organisation: &str, key: &str, version: i64) -> FromHub {
        FromHub {
            id: id.to_owned(),
            organisation_id: organisation.to_owned(),
            key: key.to_owned(),
            name: format!("{key} {version}"),
            archived_at: None,
            version,
        }
    }

    /// Id, key, name, whether archived and the id in Hub.
    type Row = (String, String, String, bool, Option<String>);

    async fn here(pool: &PgPool, organisation: &str) -> Vec<Row> {
        sqlx::query_as(
            "SELECT id, key, name, archived_at IS NOT NULL, hub_id FROM workspaces
             WHERE organisation_id = $1 ORDER BY key",
        )
        .bind(organisation)
        .fetch_all(pool)
        .await
        .unwrap()
    }

    fn keys(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|row| row.1.as_str()).collect()
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn what_hub_says_is_copied_by_its_id(pool: PgPool) {
        product(&pool).await;
        let first = here(&pool, "org_a").await.remove(0);
        assert_eq!((first.1.as_str(), &first.4), ("general", &None));

        let list = [
            from_hub("w1", "hub_a", "general", 1),
            from_hub("w2", "hub_a", "web", 1),
            from_hub("w3", "hub_b", "general", 1),
            // Nobody of this one signed in here.
            from_hub("w4", "hub_nobody", "general", 1),
        ];
        assert_eq!(copy(&pool, &list).await.unwrap(), 3);
        let rows = here(&pool, "org_a").await;
        assert_eq!(keys(&rows), ["general", "web"]);
        // What was here is the oldest one of Hub now, under the same id.
        assert_eq!(rows[0].0, first.0);
        assert_eq!(rows[0].4.as_deref(), Some("w1"));
        assert_eq!(here(&pool, "org_b").await[0].4.as_deref(), Some("w3"));
        assert_eq!(copy(&pool, &list).await.unwrap(), 0);

        let mut renamed = from_hub("w2", "hub_a", "web", 3);
        renamed.archived_at = Some(Utc::now() - TimeDelta::days(1));
        copy(&pool, std::slice::from_ref(&renamed)).await.unwrap();
        // An answer from an older moment that arrives late.
        assert_eq!(copy(&pool, &list).await.unwrap(), 0);
        let web = here(&pool, "org_a").await.remove(1);
        assert_eq!((web.2.as_str(), web.3), ("web 3", true));

        // An answer never moves a workspace to another organisation, or removes one.
        let moved = from_hub("w2", "hub_b", "web", 9);
        assert_eq!(copy(&pool, &[moved]).await.unwrap(), 0);
        assert_eq!(copy(&pool, &[]).await.unwrap(), 0);
        assert_eq!(keys(&here(&pool, "org_a").await), ["general", "web"]);
        assert_eq!(keys(&here(&pool, "org_b").await), ["general"]);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn a_key_that_is_taken_is_freed_without_losing_anything(pool: PgPool) {
        product(&pool).await;
        sqlx::raw_sql(
            "INSERT INTO workspaces (id, organisation_id, key, name, hub_id) VALUES
                 ('wsk_old', 'org_a', 'web', 'Old', 'gone'),
                 ('wsk_older', 'org_a', 'web-2', 'Older', 'gone-too')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let list = [from_hub("w2", "hub_a", "web", 1)];
        copy(&pool, &list).await.unwrap();
        let rows = here(&pool, "org_a").await;
        assert_eq!(keys(&rows), ["general", "web", "web-2", "web-3"]);
        let of = |id: &str| rows.iter().find(|row| row.0 == id).unwrap().1.clone();
        assert_eq!(of("wsk_old"), "web-3");
        assert_eq!(of("wsk_older"), "web-2");
        assert_eq!(rows[1].4.as_deref(), Some("w2"));
        // Another organisation has its own keys.
        assert_eq!(keys(&here(&pool, "org_b").await), ["general"]);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn two_copies_at_once_make_nothing_twice(pool: PgPool) {
        product(&pool).await;
        let list: Vec<FromHub> = (0..20)
            .map(|n| from_hub(&format!("w{n}"), "hub_a", &format!("key-{n}"), 1))
            .collect();
        let (one, two) = tokio::join!(copy(&pool, &list), copy(&pool, &list));
        assert_eq!(one.unwrap() + two.unwrap(), 20);
        assert_eq!(here(&pool, "org_a").await.len(), 20);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn something_new_needs_a_workspace_that_is_open(pool: PgPool) {
        product(&pool).await;
        let mut connection = pool.acquire().await.unwrap();
        let only = for_new(&mut connection, "org_a", None).await.unwrap();
        assert_eq!(only.key, "general");
        // One of another organisation is unknown.
        sqlx::query("UPDATE workspaces SET key = 'theirs' WHERE organisation_id = 'org_b'")
            .execute(&pool)
            .await
            .unwrap();
        let refused = for_new(&mut connection, "org_a", Some("theirs")).await;
        assert_eq!(refused.err().unwrap().code, "unknown_workspace");
        sqlx::query("UPDATE workspaces SET archived_at = now()")
            .execute(&pool)
            .await
            .unwrap();
        for asked in [None, Some("general")] {
            let refused = for_new(&mut connection, "org_a", asked).await;
            assert_eq!(refused.err().unwrap().code, "workspace_archived");
        }
    }
}
