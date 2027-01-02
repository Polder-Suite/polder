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

use crate::{
    access::not_a_member,
    accounts::{self, MANAGE},
    auth::Actor,
    error::ApiError,
    id,
    mcp::Tool,
    theme::{self, Theme},
};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Workspace {
    /// Only for product tables. The API never shows it.
    #[serde(skip)]
    pub id: String,
    pub key: String,
    pub name: String,
    pub archived: bool,
    /// Only its members and organisation admins see it.
    pub private: bool,
    /// Whether whoever asks may change what is in it.
    #[sqlx(skip)]
    pub can_change: bool,
}

macro_rules! select_workspaces {
    () => {
        "SELECT id, key, name, archived_at IS NOT NULL AS archived, is_private AS private
         FROM workspaces WHERE organisation_id = $1"
    };
}

pub(crate) fn routes() -> Router<PgPool> {
    Router::new().route("/workspaces", get(get_all))
}

/// Everybody in the organisation can list the ones they can see.
async fn get_all(State(pool): State<PgPool>, actor: Actor) -> Result<Json<Value>, ApiError> {
    let mut connection = pool.acquire().await?;
    let items = list(&mut connection, &actor).await?;
    Ok(Json(json!({ "items": items, "next_cursor": null })))
}

/// Those that the actor can see, by name, also the archived ones.
pub async fn list(
    connection: &mut PgConnection,
    actor: &Actor,
) -> Result<Vec<Workspace>, sqlx::Error> {
    let mut found: Vec<Workspace> = sqlx::query_as(concat!(
        select_workspaces!(),
        " AND ($2::text[] IS NULL OR id = ANY ($2)) ORDER BY lower(name), key"
    ))
    .bind(&actor.organisation_id)
    .bind(actor.readable())
    .fetch_all(connection)
    .await?;
    for workspace in &mut found {
        workspace.can_change = actor.may_change(Some(&workspace.id));
    }
    Ok(found)
}

/// The workspace with this key that the actor can see. One that they cannot see is
/// answered as one that does not exist.
pub async fn find(
    connection: &mut PgConnection,
    actor: &Actor,
    key: &str,
) -> Result<Workspace, ApiError> {
    let found: Option<Workspace> = sqlx::query_as(concat!(select_workspaces!(), " AND key = $2"))
        .bind(&actor.organisation_id)
        .bind(key)
        .fetch_optional(connection)
        .await?;
    let mut workspace = found
        .filter(|workspace| actor.may_read(Some(&workspace.id)))
        .ok_or_else(|| unknown(key))?;
    workspace.can_change = actor.may_change(Some(&workspace.id));
    Ok(workspace)
}

/// For `?workspace=`: the id, or nothing for all that can be seen. An unknown key is a
/// mistake and not an empty list. A query must still filter on [`Actor::readable`].
pub async fn filter(
    connection: &mut PgConnection,
    actor: &Actor,
    key: Option<&str>,
) -> Result<Option<String>, ApiError> {
    Ok(match key {
        Some(key) => Some(find(connection, actor, key).await?.id),
        None => None,
    })
}

/// The workspace for something new: the one that is asked, or else the only one that is
/// not archived and that the actor may change.
pub async fn for_new(
    connection: &mut PgConnection,
    actor: &Actor,
    key: Option<&str>,
) -> Result<Workspace, ApiError> {
    if let Some(key) = key {
        let workspace = find(connection, actor, key).await?;
        actor.require_change(Some(&workspace.id))?;
        check_open(&workspace)?;
        return Ok(workspace);
    }
    let mut open = list(connection, actor).await?;
    open.retain(|workspace| !workspace.archived);
    let seen = !open.is_empty();
    open.retain(|workspace| workspace.can_change);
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
    match open.pop() {
        Some(workspace) => Ok(workspace),
        None if seen => Err(not_a_member()),
        None => Err(ApiError::conflict(
            "workspace_archived",
            "Every workspace here is archived",
            "Restore one in Polder Hub, or make a new one there",
        )),
    }
}

/// For a change of something that exists and that the actor can see: refuses `key` when it
/// is another workspace than the one it is in. Workspaces keep things apart, so nothing
/// moves from one to another.
pub async fn check_same(
    connection: &mut PgConnection,
    actor: &Actor,
    current_id: &str,
    key: Option<&str>,
) -> Result<(), ApiError> {
    let Some(key) = key else {
        return Ok(());
    };
    let workspace = find(connection, actor, key).await?;
    if workspace.id == current_id {
        return Ok(());
    }
    Err(ApiError::conflict(
        "workspace_fixed",
        "Nothing moves from one workspace to another",
        format!("Keep it where it is, or make a new one in the workspace {key}"),
    ))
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
    let items: Vec<Value> = list(&mut connection, actor)
        .await?
        .into_iter()
        .map(|workspace| {
            json!({
                "key": workspace.key,
                "archived": workspace.archived,
                "private": workspace.private,
                "can_change": workspace.can_change,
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
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub members: Vec<Member>,
}

/// A member of a workspace, by who they are in Hub.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Member {
    pub subject: String,
    /// `admin` or `member`.
    pub role: String,
}

/// What an organisation in Hub is called, and who its admins are.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Admins {
    pub id: String,
    /// A Hub that cannot rename organisations leaves it out.
    #[serde(default)]
    pub name: Option<String>,
    pub admins: Vec<String>,
}

/// Everything that Hub tells a product about workspaces.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Answer {
    pub workspaces: Vec<FromHub>,
    #[serde(default)]
    pub organisations: Vec<Admins>,
    /// Higher for a newer answer. A Hub without roles leaves it out.
    #[serde(default)]
    pub revision: Option<i64>,
    /// The themes that people chose. A Hub without them leaves it out.
    #[serde(default)]
    pub themes: Vec<ThemeOf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeOf {
    pub subject: String,
    pub theme: Theme,
}

/// Every workspace of every organisation with its members, the oldest first, and the
/// admins of every organisation. Only Hub calls this, for the servers of the products.
pub async fn all_for_products(pool: &PgPool) -> Result<Answer, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    // One at a time, so that a higher number is never an older answer.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('polder.roles'))")
        .execute(&mut *transaction)
        .await?;
    // One statement, so that all of it is of one moment.
    let answer: sqlx::types::Json<Answer> = sqlx::query_scalar(
        "SELECT json_build_object(
            'revision', nextval('roles_revisions'),
            'themes', (SELECT coalesce(json_agg(json_build_object(
                    'subject', t.subject, 'theme', t.theme)), '[]')
                FROM themes t),
            'workspaces', (SELECT coalesce(json_agg(json_build_object(
                    'id', w.id, 'organisation_id', w.organisation_id, 'key', w.key,
                    'name', w.name, 'archived_at', w.archived_at, 'version', w.version,
                    'private', w.is_private,
                    'members', (SELECT coalesce(json_agg(json_build_object(
                            'subject', m.subject, 'role', m.role) ORDER BY m.subject), '[]')
                        FROM workspace_members m WHERE m.workspace_id = w.id)
                ) ORDER BY w.created_at, w.id), '[]')
                FROM workspaces w),
            'organisations', (SELECT coalesce(json_agg(json_build_object(
                    'id', o.id, 'name', o.name,
                    'admins', (SELECT coalesce(json_agg(p.id ORDER BY p.id), '[]')
                        FROM people p JOIN local_accounts a ON a.person_id = p.id
                        WHERE p.organisation_id = o.id
                          AND (a.permissions IS NULL OR $1 = ANY (a.permissions)))
                )), '[]')
                FROM organisations o))",
    )
    .bind(MANAGE)
    .fetch_one(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(answer.0)
}

/// Copies what Hub said, with the oldest first. Workspaces are matched by their id in Hub,
/// and never by key or name. No workspace is ever removed, and an answer that is older
/// than what is here changes nothing. All of it happens at once or not at all. Returns how
/// many workspaces changed.
pub(crate) async fn copy(
    pool: &PgPool,
    permissions: &[&str],
    answer: &Answer,
) -> Result<usize, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    // One copy at a time in this database, also with several servers.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('polder.workspaces'))")
        .execute(&mut *transaction)
        .await?;
    let mut changed = 0;
    for workspace in &answer.workspaces {
        if copy_one(&mut transaction, workspace).await? {
            changed += 1;
        }
    }
    if let Some(revision) = answer.revision {
        let newer = sqlx::query(
            "INSERT INTO hub_roles AS r (revision) VALUES ($1)
             ON CONFLICT (only_one) DO UPDATE SET revision = excluded.revision
             WHERE r.revision < excluded.revision",
        )
        .bind(revision)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if newer == 1 {
            copy_roles(&mut transaction, permissions, answer).await?;
            for chosen in &answer.themes {
                theme::save(&mut transaction, &chosen.subject, chosen.theme).await?;
            }
        }
    }
    transaction.commit().await?;
    Ok(changed)
}

/// Who is an admin or a member, and which workspaces are private.
async fn copy_roles(
    connection: &mut PgConnection,
    permissions: &[&str],
    answer: &Answer,
) -> Result<(), sqlx::Error> {
    // Everybody may use every product, and only an admin manages accounts.
    let of_a_member: Vec<&str> = permissions
        .iter()
        .copied()
        .filter(|permission| *permission != MANAGE)
        .collect();
    for organisation in &answer.organisations {
        let found: Option<String> = sqlx::query_scalar(
            "UPDATE hub_organisations SET has_roles = true
             WHERE hub_organisation_id = $1 RETURNING organisation_id",
        )
        .bind(&organisation.id)
        .fetch_optional(&mut *connection)
        .await?;
        let Some(here) = found else {
            continue;
        };
        // So that nobody changes a token or an account on what no longer holds.
        accounts::lock(connection, &here).await?;
        if let Some(name) = &organisation.name {
            rename_organisation(connection, &here, name.trim()).await?;
        }
        sqlx::query("DELETE FROM organisation_admins WHERE organisation_id = $1")
            .bind(&here)
            .execute(&mut *connection)
            .await?;
        sqlx::query(
            "INSERT INTO organisation_admins (organisation_id, subject)
             SELECT $1, subject FROM unnest($2::text[]) AS subject",
        )
        .bind(&here)
        .bind(&organisation.admins)
        .execute(&mut *connection)
        .await?;
        // An account has what the role says, also for sessions and tokens that exist.
        sqlx::query(
            "UPDATE local_accounts a
             SET permissions = CASE WHEN l.subject = ANY ($2) THEN NULL ELSE $3::text[] END
             FROM people p JOIN linked_people l ON l.person_id = p.id
             WHERE a.person_id = p.id AND p.organisation_id = $1",
        )
        .bind(&here)
        .bind(&organisation.admins)
        .bind(&of_a_member)
        .execute(&mut *connection)
        .await?;
    }
    for workspace in &answer.workspaces {
        let found: Option<(String, String)> = sqlx::query_as(
            "UPDATE workspaces SET is_private = $2 WHERE hub_id = $1
             RETURNING organisation_id, id",
        )
        .bind(&workspace.id)
        .bind(workspace.private)
        .fetch_optional(&mut *connection)
        .await?;
        let Some((organisation_id, id)) = found else {
            continue;
        };
        sqlx::query("DELETE FROM workspace_members WHERE workspace_id = $1")
            .bind(&id)
            .execute(&mut *connection)
            .await?;
        let subjects: Vec<&str> = workspace
            .members
            .iter()
            .map(|member| member.subject.as_str())
            .collect();
        let roles: Vec<&str> = workspace
            .members
            .iter()
            .map(|member| member.role.as_str())
            .collect();
        sqlx::query(
            "INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
             SELECT $1, $2, subject, role FROM unnest($3::text[], $4::text[]) AS m(subject, role)",
        )
        .bind(&organisation_id)
        .bind(&id)
        .bind(&subjects)
        .bind(&roles)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

/// Follows a new name in Hub, with a number after it when another organisation here has
/// that name.
async fn rename_organisation(
    connection: &mut PgConnection,
    organisation_id: &str,
    name: &str,
) -> Result<(), sqlx::Error> {
    // Room for the number within the longest name.
    let start: String = name.chars().take(110).collect();
    for number in 1..10_000 {
        let candidate = match number {
            1 => name.to_owned(),
            _ => format!("{start} {number}"),
        };
        let renamed = sqlx::query(
            "UPDATE organisations SET name = $2 WHERE id = $1 AND NOT EXISTS
                (SELECT 1 FROM organisations WHERE id <> $1 AND name = $2)",
        )
        .bind(organisation_id)
        .bind(candidate)
        .execute(&mut *connection)
        .await?;
        if renamed.rows_affected() == 1 {
            break;
        }
    }
    Ok(())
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
            // The moment of this row, so that the order of Hub, the oldest first, stays.
            "INSERT INTO workspaces
                (id, organisation_id, key, name, hub_id, archived_at, version, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, clock_timestamp())"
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
    use crate::{access::Access, auth::ActorKind};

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
            private: false,
            members: Vec::new(),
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

    async fn copy_list(pool: &PgPool, list: &[FromHub]) -> Result<usize, sqlx::Error> {
        let answer = Answer {
            workspaces: list.to_vec(),
            ..Answer::default()
        };
        copy(pool, &[], &answer).await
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
        assert_eq!(copy_list(&pool, &list).await.unwrap(), 3);
        let rows = here(&pool, "org_a").await;
        assert_eq!(keys(&rows), ["general", "web"]);
        // What was here is the oldest one of Hub now, under the same id.
        assert_eq!(rows[0].0, first.0);
        assert_eq!(rows[0].4.as_deref(), Some("w1"));
        assert_eq!(here(&pool, "org_b").await[0].4.as_deref(), Some("w3"));
        assert_eq!(copy_list(&pool, &list).await.unwrap(), 0);

        let mut renamed = from_hub("w2", "hub_a", "web", 3);
        renamed.archived_at = Some(Utc::now() - TimeDelta::days(1));
        copy_list(&pool, std::slice::from_ref(&renamed))
            .await
            .unwrap();
        // An answer from an older moment that arrives late.
        assert_eq!(copy_list(&pool, &list).await.unwrap(), 0);
        let web = here(&pool, "org_a").await.remove(1);
        assert_eq!((web.2.as_str(), web.3), ("web 3", true));

        // An answer never moves a workspace to another organisation, or removes one.
        let moved = from_hub("w2", "hub_b", "web", 9);
        assert_eq!(
            copy_list(&pool, std::slice::from_ref(&moved))
                .await
                .unwrap(),
            0
        );
        assert_eq!(copy_list(&pool, &[]).await.unwrap(), 0);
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
        copy_list(&pool, &list).await.unwrap();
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
        let (one, two) = tokio::join!(copy_list(&pool, &list), copy_list(&pool, &list));
        assert_eq!(one.unwrap() + two.unwrap(), 20);
        assert_eq!(here(&pool, "org_a").await.len(), 20);
    }

    /// Who is an admin, whether `web` is private and who is a member of it.
    async fn roles(pool: &PgPool) -> (Vec<String>, bool, Vec<String>) {
        let admins = sqlx::query_scalar("SELECT subject FROM organisation_admins ORDER BY 1")
            .fetch_all(pool)
            .await
            .unwrap();
        let private = sqlx::query_scalar("SELECT is_private FROM workspaces WHERE key = 'web'")
            .fetch_one(pool)
            .await
            .unwrap();
        let members = sqlx::query_scalar("SELECT subject FROM workspace_members ORDER BY 1")
            .fetch_all(pool)
            .await
            .unwrap();
        (admins, private, members)
    }

    fn with_roles(revision: i64, private: bool, admin: &str, members: &[(&str, &str)]) -> Answer {
        let mut web = from_hub("w1", "hub_a", "web", 1);
        web.private = private;
        web.members = members
            .iter()
            .map(|(subject, role)| Member {
                subject: (*subject).to_owned(),
                role: (*role).to_owned(),
            })
            .collect();
        Answer {
            workspaces: vec![web],
            organisations: vec![Admins {
                id: "hub_a".to_owned(),
                name: None,
                admins: vec![admin.to_owned()],
            }],
            revision: Some(revision),
            themes: Vec::new(),
        }
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn roles_are_copied_as_a_whole_and_never_from_an_older_answer(pool: PgPool) {
        product(&pool).await;
        let newer = with_roles(5, true, "ada", &[("bo", "member")]);
        copy(&pool, &[], &newer).await.unwrap();
        let now = (vec!["ada".to_owned()], true, vec!["bo".to_owned()]);
        assert_eq!(roles(&pool).await, now);

        let older = with_roles(4, false, "bo", &[("ada", "admin")]);
        copy(&pool, &[], &older).await.unwrap();
        assert_eq!(roles(&pool).await, now);
        copy(&pool, &[], &Answer::default()).await.unwrap();
        assert_eq!(roles(&pool).await, now);

        // What fails halfway changes nothing.
        let broken = with_roles(6, false, "bo", &[("ada", "owner")]);
        assert!(copy(&pool, &[], &broken).await.is_err());
        assert_eq!(roles(&pool).await, now);

        let next = with_roles(7, false, "bo", &[]);
        copy(&pool, &[], &next).await.unwrap();
        assert_eq!(
            roles(&pool).await,
            (vec!["bo".to_owned()], false, Vec::<String>::new())
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn something_new_needs_a_workspace_that_is_open(pool: PgPool) {
        product(&pool).await;
        let mut connection = pool.acquire().await.unwrap();
        let actor = Actor {
            organisation_id: "org_a".to_owned(),
            token_id: "tok_test".to_owned(),
            kind: ActorKind::Person,
            person_key: None,
            permissions: Vec::new(),
            is_session: false,
            access: Access::Everything,
            role: None,
        };
        let only = for_new(&mut connection, &actor, None).await.unwrap();
        assert_eq!(only.key, "general");
        // One of another organisation is unknown.
        sqlx::query("UPDATE workspaces SET key = 'theirs' WHERE organisation_id = 'org_b'")
            .execute(&pool)
            .await
            .unwrap();
        let refused = for_new(&mut connection, &actor, Some("theirs")).await;
        assert_eq!(refused.err().unwrap().code, "unknown_workspace");
        sqlx::query("UPDATE workspaces SET archived_at = now()")
            .execute(&pool)
            .await
            .unwrap();
        for asked in [None, Some("general")] {
            let refused = for_new(&mut connection, &actor, asked).await;
            assert_eq!(refused.err().unwrap().code, "workspace_archived");
        }
    }
}
