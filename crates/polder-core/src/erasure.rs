//! Deleting the account of a person, and the data of an organisation that had nobody else.
//!
//! The person stays as "Deleted person" under a new key, so that the work of their team
//! keeps its history. What someone typed, such as a name in a page, stays as it is.
//!
//! Hub does this when someone asks, and every product when it hears about it from Hub.
//! Each product says in its [`Erasure`] what its own tables need. Both functions run in
//! the transaction of the caller, so that all of it happens or nothing.

use std::{future::Future, pin::Pin};

use serde_json::json;
use sqlx::PgConnection;

use crate::{accounts, audit};

/// The name of everybody who deleted their account.
pub const DELETED_NAME: &str = "Deleted person";
/// Their key, with a number behind it when it is taken.
const DELETED_KEY: &str = "deleted-person";

pub type Erasing<'a> = Pin<Box<dyn Future<Output = Result<(), sqlx::Error>> + Send + 'a>>;

/// What the tables of one product need. Tables with a foreign key to the key of a person
/// follow the new key by themselves, with `ON UPDATE CASCADE`.
pub struct Erasure {
    /// Deletes everything of the organisation with this id from the product's own tables.
    pub organisation: for<'a> fn(&'a mut PgConnection, &'a str) -> Erasing<'a>,
    /// Replaces the key of a person in the columns that the database does not follow,
    /// and removes what else the product keeps about them.
    pub person: for<'a> fn(&'a mut PgConnection, &'a Renamed) -> Erasing<'a>,
}

impl Erasure {
    /// For a product without tables of its own.
    pub const NONE: Self = Self {
        organisation: |_, _| Box::pin(async { Ok(()) }),
        person: |_, _| Box::pin(async { Ok(()) }),
    };
}

/// A person who gets a new key.
pub struct Renamed {
    pub organisation_id: String,
    pub person_id: String,
    pub old_key: String,
    pub new_key: String,
}

/// Lets this transaction change what is otherwise permanent, such as timelines.
async fn allow(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT set_config('polder.erasing', 'on', true)")
        .execute(connection)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Person {
    key: String,
    name: String,
    subject: String,
    is_deleted: bool,
}

/// Removes the account of this person and everything that says who they were. Their
/// sessions and their personal and agent tokens end. Does nothing when that was done
/// already. The caller holds no other organisation than this one locked, or locks them
/// in the order of their ids.
pub async fn person(
    connection: &mut PgConnection,
    erasure: &Erasure,
    organisation_id: &str,
    person_id: &str,
) -> Result<(), sqlx::Error> {
    accounts::lock(connection, organisation_id).await?;
    let found: Option<Person> = sqlx::query_as(
        // In a product they are known by their subject in Hub, and in Hub by their id.
        "SELECT p.key, p.name, coalesce(l.subject, p.id) AS subject,
             p.deleted_at IS NOT NULL AS is_deleted
         FROM people p LEFT JOIN linked_people l ON l.person_id = p.id
         WHERE p.organisation_id = $1 AND p.id = $2
         FOR UPDATE OF p",
    )
    .bind(organisation_id)
    .bind(person_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(found) = found.filter(|found| !found.is_deleted) else {
        return Ok(());
    };
    let renamed = Renamed {
        organisation_id: organisation_id.to_owned(),
        person_id: person_id.to_owned(),
        new_key: free_key(connection, organisation_id).await?,
        old_key: found.key,
    };
    allow(connection).await?;
    forget_answers(connection, &renamed, &found.name).await?;
    rewrite_audit_log(connection, &renamed).await?;
    sqlx::query(
        "UPDATE tokens SET revoked_at = coalesce(revoked_at, now()), name = 'Deleted'
         WHERE organisation_id = $1 AND person_key = $2",
    )
    .bind(organisation_id)
    .bind(&renamed.old_key)
    .execute(&mut *connection)
    .await?;
    // Also the invitations that they made, because whoever made one can use it.
    sqlx::query("DELETE FROM sign_in_links WHERE person_id = $1 OR made_by = $1")
        .bind(person_id)
        .execute(&mut *connection)
        .await?;
    sqlx::query("DELETE FROM local_accounts WHERE person_id = $1")
        .bind(person_id)
        .execute(&mut *connection)
        .await?;
    sqlx::query("DELETE FROM workspace_members WHERE organisation_id = $1 AND subject = $2")
        .bind(organisation_id)
        .bind(&found.subject)
        .execute(&mut *connection)
        .await?;
    sqlx::query("DELETE FROM organisation_admins WHERE organisation_id = $1 AND subject = $2")
        .bind(organisation_id)
        .bind(&found.subject)
        .execute(&mut *connection)
        .await?;
    sqlx::query("DELETE FROM themes WHERE subject = $1 OR subject = $2")
        .bind(&found.subject)
        .bind(person_id)
        .execute(&mut *connection)
        .await?;
    // The link stays, so that nobody signs in as them, also not before the next check.
    sqlx::query(
        "UPDATE linked_people SET blocked_at = coalesce(blocked_at, now()) WHERE person_id = $1",
    )
    .bind(person_id)
    .execute(&mut *connection)
    .await?;
    (erasure.person)(connection, &renamed).await?;
    sqlx::query(
        "UPDATE people SET key = $2, name = $3, email = NULL, deleted_at = now() WHERE id = $1",
    )
    .bind(person_id)
    .bind(&renamed.new_key)
    .bind(DELETED_NAME)
    .execute(&mut *connection)
    .await?;
    audit::record_server(
        connection,
        organisation_id,
        "account.deleted",
        &renamed.new_key,
        json!({}),
    )
    .await
}

async fn free_key(
    connection: &mut PgConnection,
    organisation_id: &str,
) -> Result<String, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT key FROM (
             SELECT n, CASE n WHEN 1 THEN $2 ELSE $2 || '-' || n END AS key
             FROM generate_series(1, (SELECT count(*) + 1 FROM people
                 WHERE organisation_id = $1)) AS n) AS wanted
         WHERE NOT EXISTS
             (SELECT 1 FROM people p WHERE p.organisation_id = $1 AND p.key = wanted.key)
         ORDER BY n LIMIT 1",
    )
    .bind(organisation_id)
    .bind(DELETED_KEY)
    .fetch_one(connection)
    .await
}

/// Answers that are kept for an `Idempotency-Key` can hold the key, name or email.
async fn forget_answers(
    connection: &mut PgConnection,
    renamed: &Renamed,
    name: &str,
) -> Result<(), sqlx::Error> {
    // Their own go, and so do those of others that nobody can ask for anymore.
    sqlx::query(
        "DELETE FROM idempotency_keys i USING tokens t
         WHERE t.id = i.token_id AND t.organisation_id = $1
           AND (t.person_key = $2 OR i.created_at < now() - interval '24 hours')",
    )
    .bind(&renamed.organisation_id)
    .bind(&renamed.old_key)
    .execute(&mut *connection)
    .await?;
    // Of the rest only the text goes, so that the same request does not run again.
    let quoted = [renamed.old_key.as_str(), name].map(|text| json!(text).to_string());
    sqlx::query(
        "UPDATE idempotency_keys i SET body = NULL FROM tokens t
         WHERE t.id = i.token_id AND t.organisation_id = $1
           AND (position(convert_to($2, 'UTF8') IN i.body) > 0
             OR position(convert_to($3, 'UTF8') IN i.body) > 0)",
    )
    .bind(&renamed.organisation_id)
    .bind(&quoted[0])
    .bind(&quoted[1])
    .execute(connection)
    .await?;
    Ok(())
}

/// Actions whose target is the key of a person.
const ABOUT_A_PERSON: &[&str] = &[
    "account.linked",
    "account.made",
    "invitation.made",
    "link.withdrawn",
    "person.blocked",
    "person.blocked_by_hub",
    "person.connected",
    "person.saved",
    "person.unblocked",
    "person.unblocked_by_hub",
    "role.changed",
    "session.ended",
    "session.started",
    "setup.done",
    "sign_in_link.made",
    "sign_in_link.used",
    "signup.done",
    "theme.changed",
];

/// Call this before the tokens of the person get the new key.
async fn rewrite_audit_log(
    connection: &mut PgConnection,
    renamed: &Renamed,
) -> Result<(), sqlx::Error> {
    // The names that they gave their tokens.
    sqlx::query(
        "UPDATE audit_log SET details = details - 'name'
         WHERE organisation_id = $1 AND action LIKE 'token.%' AND target IN
             (SELECT id FROM tokens WHERE organisation_id = $1 AND person_key = $2)",
    )
    .bind(&renamed.organisation_id)
    .bind(&renamed.old_key)
    .execute(&mut *connection)
    .await?;
    // Their name, email and login at the sign-in provider.
    sqlx::query(
        "UPDATE audit_log SET target = $3, details = details - '{name,email,github,account,as}'::text[]
         WHERE organisation_id = $1 AND target = $2 AND action = ANY ($4)",
    )
    .bind(&renamed.organisation_id)
    .bind(&renamed.old_key)
    .bind(&renamed.new_key)
    .bind(ABOUT_A_PERSON)
    .execute(&mut *connection)
    .await?;
    sqlx::query(
        "UPDATE audit_log SET
             person_key = CASE WHEN person_key = $2 THEN $3 ELSE person_key END,
             details = rename_person(details, $2, $3)
         WHERE organisation_id = $1
           AND (person_key = $2 OR position(to_jsonb($2::text)::text IN details::text) > 0)",
    )
    .bind(&renamed.organisation_id)
    .bind(&renamed.old_key)
    .bind(&renamed.new_key)
    .execute(connection)
    .await?;
    Ok(())
}

/// Deletes an organisation and everything in it. Does nothing when it is gone.
pub async fn organisation(
    connection: &mut PgConnection,
    erasure: &Erasure,
    organisation_id: &str,
) -> Result<(), sqlx::Error> {
    // Nothing new can refer to it while this runs.
    sqlx::query("SELECT 1 FROM organisations WHERE id = $1 FOR UPDATE")
        .bind(organisation_id)
        .execute(&mut *connection)
        .await?;
    allow(connection).await?;
    (erasure.organisation)(connection, organisation_id).await?;
    // In an order that leaves nothing pointing to what is gone.
    for statement in [
        "DELETE FROM idempotency_keys WHERE token_id IN
            (SELECT id FROM tokens WHERE organisation_id = $1)",
        "DELETE FROM audit_log WHERE organisation_id = $1",
        "DELETE FROM themes WHERE subject IN
            (SELECT coalesce(l.subject, p.id) FROM people p
             LEFT JOIN linked_people l ON l.person_id = p.id WHERE p.organisation_id = $1)",
        "DELETE FROM sign_in_links WHERE person_id IN
            (SELECT id FROM people WHERE organisation_id = $1)",
        "DELETE FROM linked_people WHERE person_id IN
            (SELECT id FROM people WHERE organisation_id = $1)",
        "DELETE FROM local_accounts WHERE person_id IN
            (SELECT id FROM people WHERE organisation_id = $1)",
        "DELETE FROM organisation_admins WHERE organisation_id = $1",
        "DELETE FROM workspace_members WHERE organisation_id = $1",
        "DELETE FROM hub_organisations WHERE organisation_id = $1",
        "DELETE FROM tokens WHERE organisation_id = $1",
        "DELETE FROM people WHERE organisation_id = $1",
        "DELETE FROM workspaces WHERE organisation_id = $1",
        "DELETE FROM organisations WHERE id = $1",
    ] {
        sqlx::query(statement)
            .bind(organisation_id)
            .execute(&mut *connection)
            .await?;
    }
    Ok(())
}
