-- Signing in with Polder Hub, over OpenID Connect.

-- Empty for someone who only signs in with Hub.
ALTER TABLE local_accounts ALTER COLUMN password_hash DROP NOT NULL;

-- At most one row. Without it everybody signs in with a password.
CREATE TABLE hub_connection (
    only_one             boolean PRIMARY KEY DEFAULT true CHECK (only_one),
    -- Scheme, host and port. This is also what Hub calls itself in its tokens.
    address              text NOT NULL,
    client_id            text NOT NULL,
    -- Not a hash, because this product must send it.
    client_secret        text NOT NULL,
    -- With these permissions everybody in Hub gets in. Empty means only people who
    -- have an account or an invitation here.
    everyone_permissions text[],
    connected_at         timestamptz NOT NULL DEFAULT now(),
    -- The first time that someone signed in with it. Until then passwords keep
    -- working for everybody, so that a wrong setting locks nobody out.
    confirmed_at         timestamptz
);

-- Which person here is which one there. Only made by someone who proved to be both.
CREATE TABLE linked_people (
    person_id  text PRIMARY KEY REFERENCES people (id),
    -- The address of Hub.
    issuer     text NOT NULL,
    -- The id of the person in Hub.
    subject    text NOT NULL,
    -- Someone took away the sign-in here. The link stays, because otherwise they
    -- could come back as somebody new.
    removed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (issuer, subject)
);

-- What this browser is in the middle of, while it is at Hub.
CREATE TABLE sign_in_flows (
    -- SHA-256 of the state in the address.
    hash          bytea PRIMARY KEY,
    -- SHA-256 of the cookie, so that only the same browser can finish.
    browser_hash  bytea NOT NULL,
    kind          text NOT NULL,
    issuer        text NOT NULL,
    verifier      text NOT NULL,
    nonce         text NOT NULL,
    return_to     text NOT NULL,
    -- The session that started it, for what needs one.
    token_id      text REFERENCES tokens (id),
    -- The link that someone opened, for an invitation.
    link_hash     bytea,
    -- Of the first account, during setup.
    password_hash text,
    -- Who signed in there, for someone who is not known here yet.
    who           jsonb,
    expires_at    timestamptz NOT NULL
);
CREATE INDEX ON sign_in_flows (expires_at);
