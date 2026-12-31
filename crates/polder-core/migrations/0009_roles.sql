-- Who may read and change which workspace. Hub decides it, and every product keeps a copy.

ALTER TABLE workspaces ADD COLUMN is_private boolean NOT NULL DEFAULT false;

-- People are named by their subject, which is their id in Hub. So someone can be a member
-- in a product before they first sign in there.
CREATE TABLE workspace_members (
    organisation_id text NOT NULL,
    workspace_id    text NOT NULL,
    subject         text NOT NULL,
    role            text NOT NULL CHECK (role IN ('admin', 'member')),
    PRIMARY KEY (workspace_id, subject),
    CONSTRAINT workspace_members_of_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id)
);
CREATE INDEX ON workspace_members (subject);

-- Only in a product. Hub reads the accounts themselves.
CREATE TABLE organisation_admins (
    organisation_id text NOT NULL REFERENCES organisations (id),
    subject         text NOT NULL,
    PRIMARY KEY (organisation_id, subject)
);

-- Until a copy with roles came in, everybody may do what they could before.
ALTER TABLE hub_organisations ADD COLUMN has_roles boolean NOT NULL DEFAULT false;

-- In a product: which answer of Hub the roles come from, so that an older one does not
-- replace a newer one.
CREATE TABLE hub_roles (
    only_one boolean PRIMARY KEY DEFAULT true CHECK (only_one),
    revision bigint NOT NULL
);

-- In Hub: numbers those answers.
CREATE SEQUENCE roles_revisions;

-- What the sender could read when an answer was stored. Empty means everything.
ALTER TABLE idempotency_keys ADD COLUMN seen text[];
