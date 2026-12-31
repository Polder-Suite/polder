-- Signing in with Polder Hub, over OpenID Connect. Only Hub still makes passwords.

-- Empty in a product, where accounts have no password.
ALTER TABLE local_accounts ALTER COLUMN password_hash DROP NOT NULL;

-- Empty for the link that the command `sign-in` makes.
ALTER TABLE sign_in_links ALTER COLUMN made_by DROP NOT NULL;

-- Empty for what the server or its command line did, with the kind `server`.
ALTER TABLE audit_log ALTER COLUMN token_id DROP NOT NULL;

-- Which workspace here is which one there. A name that is the same is no proof.
CREATE TABLE hub_workspaces (
    hub_workspace_id     text PRIMARY KEY,
    workspace_id         text NOT NULL UNIQUE REFERENCES workspaces (id),
    -- With these permissions everybody of that workspace gets in. Empty means only people
    -- who were given access.
    everyone_permissions text[]
);

-- Which person here is which one there. A key, name or email that is the same is no proof.
-- The link stays when access is taken away, so that they cannot come back as somebody new.
CREATE TABLE linked_people (
    -- The id of the person in Hub.
    subject    text PRIMARY KEY,
    person_id  text NOT NULL UNIQUE REFERENCES people (id),
    -- Set when Hub reports this person as blocked, and cleared when unblocked.
    blocked_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);

-- What this browser is in the middle of, while it is at Hub.
CREATE TABLE sign_in_flows (
    -- SHA-256 of the state in the address.
    hash         bytea PRIMARY KEY,
    -- SHA-256 of the cookie, so that only the same browser can finish.
    browser_hash bytea NOT NULL,
    verifier     text NOT NULL,
    nonce        text NOT NULL,
    return_to    text NOT NULL,
    expires_at   timestamptz NOT NULL
);
CREATE INDEX ON sign_in_flows (expires_at);
