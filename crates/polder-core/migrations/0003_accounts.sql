-- One-use links to choose a password, for a new account or an existing one.
CREATE TABLE sign_in_links (
    -- One per person, so a new link replaces the old one. A link that was used
    -- or withdrawn is deleted, and the audit log remembers it.
    person_id   text PRIMARY KEY REFERENCES people (id),
    -- SHA-256 of the secret in the link. The secret is shown once and never stored.
    hash        bytea NOT NULL UNIQUE,
    -- True for a new password on an account that exists. It then keeps its permissions.
    is_reset    boolean NOT NULL,
    -- For the new account. Empty means all, like in local_accounts.
    permissions text[],
    -- Links stop working when the account of the person who made them is removed.
    made_by     text NOT NULL REFERENCES people (id),
    expires_at  timestamptz NOT NULL,
    CHECK (NOT is_reset OR permissions IS NULL)
);
CREATE INDEX ON sign_in_links (made_by);
