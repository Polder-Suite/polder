//! The queries to find out what deleting an account does, and to do it.

use polder_core::{
    accounts::{self, Permissions},
    auth::Actor,
    erasure,
    error::ApiError,
};
use sqlx::PgConnection;

use super::{domain::Outcome, erasure::ERASURE};
use crate::roles;

#[derive(sqlx::FromRow)]
pub(super) struct Person {
    id: String,
    organisation_id: String,
    organisation: String,
    permissions: Permissions,
}

/// The person of this session and those of the same account at the provider, in the order in
/// which their organisations are locked.
pub(super) async fn mine(
    connection: &mut PgConnection,
    actor: &Actor,
) -> Result<Vec<Person>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.organisation_id, o.name AS organisation, a.permissions
         FROM people p
         JOIN organisations o ON o.id = p.organisation_id
         JOIN local_accounts a ON a.person_id = p.id
         WHERE (p.organisation_id = $1 AND p.key = $2)
            OR p.id IN (SELECT other.person_id FROM people me
                JOIN linked_accounts mine ON mine.person_id = me.id
                JOIN linked_accounts other
                    ON other.provider = mine.provider AND other.subject = mine.subject
                WHERE me.organisation_id = $1 AND me.key = $2)
         ORDER BY p.organisation_id",
    )
    .bind(&actor.organisation_id)
    .bind(actor.person()?)
    .fetch_all(connection)
    .await?)
}

/// Locks the organisations of these people, so that the answer still holds when it is
/// acted on.
pub(super) async fn outcomes(
    connection: &mut PgConnection,
    people: &[Person],
) -> Result<Vec<Outcome>, ApiError> {
    let mut found = Vec::new();
    for person in people {
        accounts::lock(connection, &person.organisation_id).await?;
        let others: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM local_accounts a
             JOIN people p ON p.id = a.person_id
             WHERE p.organisation_id = $1 AND p.id <> $2)",
        )
        .bind(&person.organisation_id)
        .bind(&person.id)
        .fetch_one(&mut *connection)
        .await?;
        let needs_admin = others
            && match roles::check_admin_stays(
                connection,
                &person.organisation_id,
                &person.id,
                &person.permissions,
            )
            .await
            {
                Ok(()) => false,
                Err(error) if error.code == "last_account" => true,
                Err(error) => return Err(error),
            };
        found.push(Outcome {
            name: person.organisation.clone(),
            deleted: !others,
            needs_admin,
            organisation_id: person.organisation_id.clone(),
            person_id: person.id.clone(),
        });
    }
    Ok(found)
}

pub(super) async fn delete(
    connection: &mut PgConnection,
    outcome: &Outcome,
) -> Result<(), ApiError> {
    let organisation_id = &outcome.organisation_id;
    if outcome.deleted {
        sqlx::query("INSERT INTO deleted_organisations (id) VALUES ($1)")
            .bind(organisation_id)
            .execute(&mut *connection)
            .await?;
        erasure::organisation(connection, &ERASURE, organisation_id).await?;
    } else {
        erasure::person(connection, &ERASURE, organisation_id, &outcome.person_id).await?;
    }
    Ok(())
}
