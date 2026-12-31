-- One GitHub account can be a person in several workspaces, one in each. So someone who
-- already has an account can accept an invitation.
ALTER TABLE github_accounts
    DROP CONSTRAINT github_accounts_pkey,
    DROP CONSTRAINT github_accounts_person_id_key,
    ADD PRIMARY KEY (person_id),
    -- Signing in goes to the workspace that was used last.
    ADD COLUMN used_at timestamptz NOT NULL DEFAULT now();
CREATE INDEX ON github_accounts (github_id);
