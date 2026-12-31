-- Signing in with Polder Hub, over OpenID Connect. Only Hub still makes passwords.

-- In a product this is an old password. It works once, to show whose account it is, and is
-- deleted after that.
ALTER TABLE local_accounts ALTER COLUMN password_hash DROP NOT NULL;

-- Invitations and links for a new password come from Hub now, and it has none yet. What is
-- left here is the link that the command `sign-in` makes, which nobody made.
DELETE FROM sign_in_links;
ALTER TABLE sign_in_links ALTER COLUMN made_by DROP NOT NULL;

-- Empty for what the server or its command line did, with the kind `server`.
ALTER TABLE audit_log ALTER COLUMN token_id DROP NOT NULL;

-- At most one row, and none until an administrator of Hub approved this product. The
-- address of Hub is not here, because it comes from HUB_URL and can change.
CREATE TABLE hub_connection (
    only_one             boolean PRIMARY KEY DEFAULT true CHECK (only_one),
    -- What that Hub calls itself, however its address changes.
    hub_id               text NOT NULL,
    -- The public keys of that Hub, so that another one cannot say who someone is.
    keys                 jsonb NOT NULL,
    client_id            text NOT NULL,
    -- Not a hash, because this product must send it.
    client_secret        text NOT NULL,
    -- The home workspace here: the one that connected this product.
    workspace_id         text NOT NULL REFERENCES workspaces (id),
    connected_at         timestamptz NOT NULL DEFAULT now()
);

-- Which workspace here is which one there. A name that is the same is no proof.
CREATE TABLE hub_workspaces (
    hub_id               text NOT NULL,
    hub_workspace_id     text NOT NULL,
    workspace_id         text NOT NULL UNIQUE REFERENCES workspaces (id),
    -- With these permissions everybody of that workspace gets in. Empty means only people
    -- who were given access.
    everyone_permissions text[],
    PRIMARY KEY (hub_id, hub_workspace_id)
);

-- Which person here is which one there. A key, name or email that is the same is no proof.
CREATE TABLE linked_people (
    person_id  text PRIMARY KEY REFERENCES people (id),
    hub_id     text NOT NULL,
    -- The id of the person in Hub.
    subject    text NOT NULL,
    -- Someone took away the access here. The link stays, because otherwise they could come
    -- back as somebody new.
    removed_at timestamptz,
    -- Set when Hub reports this person as blocked, and cleared when unblocked.
    blocked_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (hub_id, subject)
);

-- What this browser is in the middle of, while it is at Hub.
CREATE TABLE sign_in_flows (
    -- SHA-256 of the state in the address.
    hash         bytea PRIMARY KEY,
    -- SHA-256 of the cookie, so that only the same browser can finish.
    browser_hash bytea NOT NULL,
    kind         text NOT NULL,
    -- Of the Hub that this product was connected to. Empty while connecting.
    hub_id       text,
    verifier     text NOT NULL,
    nonce        text NOT NULL,
    return_to    text NOT NULL,
    -- Who connects this product, when it has accounts already.
    person_id    text REFERENCES people (id),
    -- Who signed in there, for someone who is not known here yet.
    who          jsonb,
    expires_at   timestamptz NOT NULL
);
CREATE INDEX ON sign_in_flows (expires_at);
