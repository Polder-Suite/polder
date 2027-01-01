//! The queries on people. What is saved comes from [`super::domain`].

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};

use super::domain::Details;
use crate::{
    domain::{Key, Name},
    error::ApiError,
    id,
};

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct Person {
    id: String,
    key: String,
    name: String,
    email: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct ListedPerson {
    #[serde(flatten)]
    #[sqlx(flatten)]
    person: Person,
    /// `active` has an account here, `invited` has an open invitation of Hub, or `none`.
    sign_in: String,
    /// Of an open invitation.
    link_expires_at: Option<DateTime<Utc>>,
    /// Is known in Polder Hub.
    linked: bool,
    /// Deleted their account. Only what they worked on still names them.
    deleted: bool,
}

/// By key. `only` are the keys to keep, or everybody when there are none.
pub(super) async fn list(
    pool: &PgPool,
    organisation_id: &str,
    only: Option<&[String]>,
) -> Result<Vec<ListedPerson>, sqlx::Error> {
    sqlx::query_as(
        "SELECT p.id, p.key, p.name, p.email, l.expires_at AS link_expires_at,
            CASE WHEN a.person_id IS NOT NULL THEN 'active'
                 WHEN l.person_id IS NOT NULL THEN 'invited'
                 ELSE 'none' END AS sign_in,
            EXISTS (SELECT 1 FROM linked_people i WHERE i.person_id = p.id) AS linked,
            p.deleted_at IS NOT NULL AS deleted
         FROM people p
         LEFT JOIN local_accounts a ON a.person_id = p.id
         LEFT JOIN sign_in_links l ON l.person_id = p.id AND l.expires_at > now()
         WHERE p.organisation_id = $1 AND ($2::text[] IS NULL OR p.key = ANY ($2))
         ORDER BY p.key",
    )
    .bind(organisation_id)
    .bind(only)
    .fetch_all(pool)
    .await
}

/// Adds or changes someone. Nothing for someone who deleted their account.
pub(super) async fn save(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &Key,
    details: &Details,
) -> Result<Option<Person>, sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO people AS p (id, organisation_id, key, name, email)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (organisation_id, key)
         DO UPDATE SET name = excluded.name, email = excluded.email WHERE p.deleted_at IS NULL
         RETURNING id, key, name, email",
    )
    .bind(id::new("per"))
    .bind(organisation_id)
    .bind(key)
    .bind(&details.name)
    .bind(&details.email)
    .fetch_optional(connection)
    .await
}

/// Whether the person with this key deleted their account.
pub(crate) async fn is_deleted(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM people
         WHERE organisation_id = $1 AND key = $2 AND deleted_at IS NOT NULL)",
    )
    .bind(organisation_id)
    .bind(key)
    .fetch_one(connection)
    .await
}

/// Returns the id of the organisation, and makes it when it is new.
pub async fn ensure_organisation(
    connection: &mut PgConnection,
    name: &Name,
) -> Result<String, sqlx::Error> {
    sqlx::query(
        "INSERT INTO organisations (id, name) VALUES ($1, $2) ON CONFLICT (name) DO NOTHING",
    )
    .bind(id::new("org"))
    .bind(name)
    .execute(&mut *connection)
    .await?;
    sqlx::query_scalar("SELECT id FROM organisations WHERE name = $1")
        .bind(name)
        .fetch_one(connection)
        .await
}

/// Someone new gets the key as a name.
pub async fn ensure_person(
    connection: &mut PgConnection,
    organisation_id: &str,
    key: &Key,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO people (id, organisation_id, key, name) VALUES ($1, $2, $3, $3)
         ON CONFLICT (organisation_id, key) DO NOTHING",
    )
    .bind(id::new("per"))
    .bind(organisation_id)
    .bind(key)
    .execute(connection)
    .await?;
    Ok(())
}

/// For someone new. A person with this key is someone else, so this adds a number until
/// the key is free. Returns the id and the key.
pub(crate) async fn add_with_free_key(
    connection: &mut PgConnection,
    organisation_id: &str,
    wanted: &Key,
    name: &Name,
) -> Result<(String, String), ApiError> {
    let person_id = id::new("per");
    for number in 1..10_000 {
        let key = match number {
            1 => wanted.to_string(),
            _ => format!("{wanted}-{number}"),
        };
        let added = sqlx::query(
            "INSERT INTO people (id, organisation_id, key, name) VALUES ($1, $2, $3, $4)
             ON CONFLICT (organisation_id, key) DO NOTHING",
        )
        .bind(&person_id)
        .bind(organisation_id)
        .bind(&key)
        .bind(name)
        .execute(&mut *connection)
        .await?;
        if added.rows_affected() == 1 {
            return Ok((person_id, key));
        }
    }
    Err(ApiError::internal("no free key for a person"))
}

/// Every name must be a person in this organisation.
pub async fn check_people(
    connection: &mut PgConnection,
    organisation_id: &str,
    keys: &[String],
) -> Result<(), ApiError> {
    let missing: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT key FROM unnest($2::text[]) AS key
         WHERE NOT EXISTS
            (SELECT 1 FROM people WHERE people.organisation_id = $1 AND people.key = key.key)
         ORDER BY key",
    )
    .bind(organisation_id)
    .bind(keys)
    .fetch_all(connection)
    .await?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(ApiError::invalid(
        format!("Unknown people: {}", missing.join(", ")),
        "Add them first with PUT /v1/people/{key}",
    ))
}
