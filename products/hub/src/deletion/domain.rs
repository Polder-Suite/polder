//! What deleting an account does, and when it may happen.

use polder_core::error::ApiError;
use serde::Serialize;

/// What deleting the account does to one organisation.
#[derive(Serialize)]
pub(super) struct Outcome {
    pub name: String,
    /// Nobody else has an account there, so it goes with everything in it.
    pub deleted: bool,
    /// Others stay and this person is their only admin, so one of them must be made an
    /// admin first.
    pub needs_admin: bool,
    #[serde(skip)]
    pub organisation_id: String,
    #[serde(skip)]
    pub person_id: String,
}

/// Refuses to leave an organisation without an admin, and to do anything else than what
/// was agreed to. `agreed` are the names of the organisations that go as a whole.
pub(super) fn check(found: &[Outcome], agreed: &[String]) -> Result<(), ApiError> {
    let names = |which: fn(&Outcome) -> bool| -> Vec<&str> {
        found
            .iter()
            .filter(|outcome| which(outcome))
            .map(|outcome| outcome.name.as_str())
            .collect()
    };
    let stuck = names(|outcome| outcome.needs_admin);
    if !stuck.is_empty() {
        return Err(ApiError::conflict(
            "last_account",
            format!("You are the only admin of {}", stuck.join(", ")),
            "Make someone else an admin there first",
        ));
    }
    let mut going = names(|outcome| outcome.deleted);
    going.sort_unstable();
    let mut agreed: Vec<&str> = agreed.iter().map(String::as_str).collect();
    agreed.sort_unstable();
    if going != agreed {
        return Err(ApiError::conflict(
            "deletion_changed",
            "What deleting your account does is not what you agreed to",
            "Read GET /v1/account/deletion again, and send the names of the organisations \
             that it says are deleted",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(name: &str, deleted: bool, needs_admin: bool) -> Outcome {
        Outcome {
            name: name.to_owned(),
            deleted,
            needs_admin,
            organisation_id: format!("org_{name}"),
            person_id: format!("per_{name}"),
        }
    }

    fn code(found: &[Outcome], agreed: &[&str]) -> Option<&'static str> {
        let agreed: Vec<String> = agreed.iter().map(|name| (*name).to_owned()).collect();
        check(found, &agreed).err().map(|error| error.code)
    }

    #[test]
    fn deletes_only_what_was_agreed_to() {
        let found = [
            outcome("b", true, false),
            outcome("a", true, false),
            outcome("team", false, false),
        ];
        assert_eq!(code(&found, &["a", "b"]), None);
        for agreed in [&["a"][..], &["a", "b", "team"], &["a", "a", "b"], &[]] {
            assert_eq!(code(&found, agreed), Some("deletion_changed"));
        }
    }

    #[test]
    fn an_organisation_keeps_an_admin() {
        let found = [outcome("a", true, false), outcome("team", false, true)];
        // Also before what was agreed to is wrong.
        for agreed in [&["a"][..], &[]] {
            assert_eq!(code(&found, agreed), Some("last_account"));
        }
    }
}
