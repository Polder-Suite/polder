//! Who may read and change which workspace. This is the only place that decides it.
//!
//! It is loaded once per request, with the [`Actor`]. Everything that names a workspace
//! asks the actor, and queries filter on [`Actor::readable`], so that pages, cursors and
//! totals are right. What is in no workspace is for everybody in the organisation.
//!
//! A token of a service is of one workspace, and everything else is unknown to it. Hub
//! is the exception, where a service sees the whole organisation.

use sqlx::PgConnection;

use crate::{
    auth::{Actor, ActorKind},
    error::ApiError,
};

/// The default is nothing, so that forgetting to load it shows nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// Organisation admins, and everybody before the first roles came in.
    Everything,
    /// The ids of the workspaces.
    Only {
        read: Vec<String>,
        change: Vec<String>,
    },
}

impl Default for Access {
    fn default() -> Self {
        Self::Only {
            read: Vec::new(),
            change: Vec::new(),
        }
    }
}

/// The role of a person in their organisation, for the screens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Admin,
    #[default]
    Member,
}

impl Actor {
    /// For SQL: nothing when everything can be read, and else the ids. Use it as
    /// `($n::text[] IS NULL OR workspace_id IS NULL OR workspace_id = ANY($n))`.
    pub fn readable(&self) -> Option<&[String]> {
        match &self.access {
            Access::Everything => None,
            Access::Only { read, .. } => Some(read),
        }
    }

    /// For SQL, like [`Actor::readable`], for what can be changed.
    pub fn changeable(&self) -> Option<&[String]> {
        match &self.access {
            Access::Everything => None,
            Access::Only { change, .. } => Some(change),
        }
    }

    /// `None` is something in no workspace.
    pub fn may_read(&self, workspace_id: Option<&str>) -> bool {
        within(self.readable(), workspace_id)
    }

    pub fn may_change(&self, workspace_id: Option<&str>) -> bool {
        within(self.changeable(), workspace_id)
    }

    /// For something that the actor can see. What they cannot see must be answered as
    /// if it does not exist, before this is asked.
    pub fn require_change(&self, workspace_id: Option<&str>) -> Result<(), ApiError> {
        if self.may_change(workspace_id) {
            Ok(())
        } else {
            Err(not_a_member())
        }
    }

    /// [`Actor::require_change`], with the proof that it was asked.
    pub fn changeable_workspace(
        &self,
        workspace_id: Option<&str>,
    ) -> Result<ChangeableWorkspace, ApiError> {
        self.require_change(workspace_id)?;
        Ok(ChangeableWorkspace(workspace_id.map(str::to_owned)))
    }
}

/// A workspace that the actor may change. Only [`Actor::changeable_workspace`] makes one,
/// so a function that writes and asks for it cannot be called without the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeableWorkspace(Option<String>);

impl ChangeableWorkspace {
    /// `None` is for what is in no workspace.
    pub fn id(&self) -> Option<&str> {
        self.0.as_deref()
    }
}

fn within(ids: Option<&[String]>, workspace_id: Option<&str>) -> bool {
    match (ids, workspace_id) {
        (Some(ids), Some(id)) => ids.iter().any(|found| found == id),
        _ => true,
    }
}

pub fn not_a_member() -> ApiError {
    ApiError::forbidden(
        "not_a_member",
        "You are not a member of this workspace",
        "Ask an admin of the workspace to add you",
    )
}

#[derive(sqlx::FromRow)]
struct Person {
    /// Who they are in Hub. Empty for someone Hub does not know.
    subject: Option<String>,
    is_admin: bool,
    has_roles: bool,
}

/// Fills in what the actor may read and change. `is_hub` says that this database is the
/// one that decides, and not a copy.
pub(crate) async fn load(
    connection: &mut PgConnection,
    is_hub: bool,
    actor: &mut Actor,
) -> Result<(), sqlx::Error> {
    if actor.kind == ActorKind::Service {
        actor.role = None;
        actor.access = if is_hub {
            Access::Everything
        } else {
            let workspace: Option<String> =
                sqlx::query_scalar("SELECT workspace_id FROM tokens WHERE id = $1")
                    .bind(&actor.token_id)
                    .fetch_one(connection)
                    .await?;
            let only: Vec<String> = workspace.into_iter().collect();
            Access::Only {
                read: only.clone(),
                change: only,
            }
        };
        return Ok(());
    }
    let query = if is_hub {
        "SELECT p.id AS subject,
            coalesce(a.person_id IS NOT NULL
                AND (a.permissions IS NULL OR 'accounts:write' = ANY (a.permissions)), false)
                AS is_admin,
            true AS has_roles
         FROM people p
         LEFT JOIN local_accounts a ON a.person_id = p.id
         WHERE p.organisation_id = $1 AND p.key = $2"
    } else {
        "SELECT l.subject,
            EXISTS (SELECT 1 FROM organisation_admins o
                WHERE o.organisation_id = p.organisation_id AND o.subject = l.subject)
                AS is_admin,
            EXISTS (SELECT 1 FROM hub_organisations h
                WHERE h.organisation_id = p.organisation_id AND h.has_roles) AS has_roles
         FROM people p
         LEFT JOIN linked_people l ON l.person_id = p.id
         WHERE p.organisation_id = $1 AND p.key = $2"
    };
    let person: Option<Person> = sqlx::query_as(query)
        .bind(&actor.organisation_id)
        .bind(&actor.person_key)
        .fetch_optional(&mut *connection)
        .await?;
    let (subject, is_admin) = match person {
        Some(person) if !person.has_roles => {
            actor.access = Access::Everything;
            actor.role = None;
            return Ok(());
        }
        Some(person) => (person.subject, person.is_admin),
        None => (None, false),
    };
    if is_admin {
        actor.access = Access::Everything;
        actor.role = Some(Role::Admin);
        return Ok(());
    }
    actor.role = subject.is_some().then_some(Role::Member);
    let found: Vec<(String, bool, bool)> = sqlx::query_as(
        "SELECT w.id, w.is_private, m.subject IS NOT NULL
         FROM workspaces w
         LEFT JOIN workspace_members m ON m.workspace_id = w.id AND m.subject = $2
         WHERE w.organisation_id = $1",
    )
    .bind(&actor.organisation_id)
    .bind(&subject)
    .fetch_all(connection)
    .await?;
    let mut read = Vec::new();
    let mut change = Vec::new();
    for (id, is_private, is_member) in found {
        if is_member {
            change.push(id.clone());
        } else if !is_private && subject.is_none() {
            // Hub does not know this person, such as one made with the command `token`,
            // so nobody can make them a member. They keep what they had in open places.
            change.push(id.clone());
        }
        if is_member || !is_private {
            read.push(id);
        }
    }
    actor.access = Access::Only { read, change };
    Ok(())
}

/// The keys of the people who can be given work in a workspace: its members and the
/// admins of the organisation. Nothing when everyone can, before the first roles came
/// in. Someone whom Hub does not know cannot sign in and is not one of them. Only in a
/// product.
pub async fn members_of(
    connection: &mut PgConnection,
    organisation_id: &str,
    workspace_id: &str,
) -> Result<Option<Vec<String>>, sqlx::Error> {
    let has_roles: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM hub_organisations
         WHERE organisation_id = $1 AND has_roles)",
    )
    .bind(organisation_id)
    .fetch_one(&mut *connection)
    .await?;
    if !has_roles {
        return Ok(None);
    }
    sqlx::query_scalar(
        "SELECT p.key FROM people p JOIN linked_people l ON l.person_id = p.id
         WHERE p.organisation_id = $1
           AND (EXISTS (SELECT 1 FROM organisation_admins o
                    WHERE o.organisation_id = $1 AND o.subject = l.subject)
             OR EXISTS (SELECT 1 FROM workspace_members m
                    WHERE m.workspace_id = $2 AND m.subject = l.subject))
         ORDER BY p.key",
    )
    .bind(organisation_id)
    .bind(workspace_id)
    .fetch_all(connection)
    .await
    .map(Some)
}

/// The ids of the workspaces that this person is an admin of. Only in a product.
pub(crate) async fn administers(
    connection: &mut PgConnection,
    organisation_id: &str,
    person_key: Option<&str>,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT m.workspace_id FROM workspace_members m
         JOIN linked_people l ON l.subject = m.subject
         JOIN people p ON p.id = l.person_id
         WHERE m.organisation_id = $1 AND p.organisation_id = $1 AND p.key = $2
           AND m.role = 'admin'",
    )
    .bind(organisation_id)
    .bind(person_key)
    .fetch_all(connection)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_workspace_that_may_be_changed_gives_the_proof() {
        let actor = Actor {
            access: Access::Only {
                read: vec!["wsk_1".to_owned(), "wsk_2".to_owned()],
                change: vec!["wsk_1".to_owned()],
            },
            organisation_id: "org_1".to_owned(),
            token_id: "tok_1".to_owned(),
            kind: ActorKind::Person,
            person_key: Some("noor".to_owned()),
            permissions: Vec::new(),
            is_session: false,
            role: Some(Role::Member),
        };
        let proof = actor.changeable_workspace(Some("wsk_1")).unwrap();
        assert_eq!(proof.id(), Some("wsk_1"));
        assert_eq!(actor.changeable_workspace(None).unwrap().id(), None);
        for id in ["wsk_2", "wsk_3"] {
            let error = actor.changeable_workspace(Some(id)).unwrap_err();
            assert_eq!(error.code, "not_a_member");
        }
    }
}
