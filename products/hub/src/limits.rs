//! What an organisation can have in Hub when limits are on.

use polder_core::limits::Limit;

/// Who can log in. No trigger checks it, because an account is in several tables.
pub(crate) const ACCOUNTS: Limit = Limit::new(
    "accounts",
    50,
    "people who can log in, with open invitations",
    "people",
)
.only(
    "t.deleted_at IS NULL
     AND NOT EXISTS (SELECT 1 FROM blocked_people b WHERE b.person_id = t.id)
     AND (EXISTS (SELECT 1 FROM local_accounts a WHERE a.person_id = t.id)
          OR EXISTS (SELECT 1 FROM sign_in_links l
                     WHERE l.person_id = t.id AND l.expires_at > now()))",
);

pub(crate) const LIMITS: &[Limit] = &[
    ACCOUNTS,
    Limit::new(
        "workspaces",
        20,
        "workspaces, with the archived ones",
        "workspaces",
    ),
];
