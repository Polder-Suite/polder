-- Tables every Polder product has in its own database.
-- Versions below 1000 belong to polder-core, higher ones to the product.

CREATE TABLE workspaces (
    id         text PRIMARY KEY,
    name       text NOT NULL UNIQUE,
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE people (
    id           text PRIMARY KEY,
    workspace_id text NOT NULL REFERENCES workspaces (id),
    key          text NOT NULL,
    name         text NOT NULL,
    email        text,
    created_at   timestamptz NOT NULL DEFAULT now(),
    UNIQUE (workspace_id, key)
);

CREATE TABLE tokens (
    id           text PRIMARY KEY,
    workspace_id text NOT NULL REFERENCES workspaces (id),
    name         text NOT NULL,
    -- SHA-256 of the token. The token itself is shown once and never stored.
    hash         bytea NOT NULL UNIQUE,
    kind         text NOT NULL CHECK (kind IN ('person', 'agent', 'service')),
    person_key   text,
    permissions  text[] NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    revoked_at   timestamptz,
    FOREIGN KEY (workspace_id, person_key) REFERENCES people (workspace_id, key),
    -- An agent always acts for a person. A service never does.
    CHECK ((kind = 'service') = (person_key IS NULL))
);

CREATE TABLE audit_log (
    id           bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    workspace_id text NOT NULL REFERENCES workspaces (id),
    at           timestamptz NOT NULL DEFAULT now(),
    token_id     text NOT NULL REFERENCES tokens (id),
    actor_kind   text NOT NULL,
    person_key   text,
    action       text NOT NULL,
    target       text NOT NULL,
    details      jsonb NOT NULL
);
CREATE INDEX ON audit_log (workspace_id, id);

CREATE TABLE idempotency_keys (
    token_id     text NOT NULL REFERENCES tokens (id),
    key          text NOT NULL,
    request_hash bytea NOT NULL,
    -- Empty while the first request is still running.
    status       smallint,
    content_type text,
    body         bytea,
    created_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (token_id, key)
);
