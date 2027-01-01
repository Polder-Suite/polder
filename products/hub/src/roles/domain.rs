//! What a role is, and what it may do.

use polder_core::accounts::{self, Permissions};
use serde::{Deserialize, Serialize};

/// Also the role of someone in one workspace.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Role {
    Admin,
    #[default]
    Member,
}

impl Role {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Member => "member",
        }
    }

    /// What the account of someone with this role has in Hub.
    pub(crate) fn permissions(self) -> Permissions {
        match self {
            Self::Admin => None,
            Self::Member => Some(vec![crate::USE.to_owned()]),
        }
    }

    pub(super) fn of(permissions: &Permissions) -> Self {
        if accounts::covers(permissions, &Some(vec!["accounts:write".to_owned()])) {
            Self::Admin
        } else {
            Self::Member
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_has_the_role_that_gave_it_its_permissions() {
        for role in [Role::Admin, Role::Member] {
            assert_eq!(Role::of(&role.permissions()), role);
        }
        let manages = Some(vec!["accounts:write".to_owned()]);
        assert_eq!(Role::of(&manages), Role::Admin);
        assert_eq!(Role::of(&Some(Vec::new())), Role::Member);
    }
}
