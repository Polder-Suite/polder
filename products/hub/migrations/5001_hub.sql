-- The products that use this Hub, and signing in to them.

-- Exactly one row. Products know this Hub by its id, also when its address changes.
CREATE TABLE installation (
    only_one          boolean PRIMARY KEY DEFAULT true CHECK (only_one),
    id                text NOT NULL DEFAULT 'hub_' || replace(gen_random_uuid()::text, '-', ''),
    -- The workspace of the first setup. Only it connects and removes products.
    home_workspace_id text REFERENCES workspaces (id)
);
INSERT INTO installation DEFAULT VALUES;

CREATE TABLE products (
    -- Also the client id.
    id              text PRIMARY KEY,
    workspace_id    text NOT NULL REFERENCES workspaces (id),
    name            text NOT NULL,
    -- Scheme, host and port. People are only ever sent back to this address.
    address         text NOT NULL,
    -- SHA-256 of the client secret. The product has the secret itself. Empty after the
    -- product was removed.
    secret_hash     bytea UNIQUE,
    approved_by     text NOT NULL REFERENCES people (id),
    approved_at     timestamptz NOT NULL DEFAULT now(),
    last_contact_at timestamptz NOT NULL DEFAULT now(),
    -- The row stays, so that a product that comes back still knows its people.
    removed_at      timestamptz,
    UNIQUE (workspace_id, address),
    CHECK ((secret_hash IS NULL) = (removed_at IS NOT NULL))
);

-- An administrator approved a product, and its server did not ask for the secret yet.
CREATE TABLE approvals (
    -- SHA-256 of the code.
    hash       bytea PRIMARY KEY,
    person_id  text NOT NULL REFERENCES people (id),
    name       text NOT NULL,
    address    text NOT NULL,
    challenge  text NOT NULL,
    expires_at timestamptz NOT NULL
);

-- Someone is on the way back to a product.
CREATE TABLE sign_in_codes (
    -- SHA-256 of the code.
    hash         bytea PRIMARY KEY,
    product_id   text NOT NULL REFERENCES products (id),
    person_id    text NOT NULL REFERENCES people (id),
    redirect_uri text NOT NULL,
    challenge    text NOT NULL,
    nonce        text NOT NULL,
    expires_at   timestamptz NOT NULL
);

-- Who signed in where, to show it to administrators.
CREATE TABLE product_people (
    product_id      text NOT NULL REFERENCES products (id),
    person_id       text NOT NULL REFERENCES people (id),
    last_sign_in_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (product_id, person_id)
);

-- The oldest one signs. A product keeps the public half from when it was approved.
CREATE TABLE signing_keys (
    id          text PRIMARY KEY,
    -- Ed25519, as PKCS#8 in PEM.
    private_key text NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now()
);

-- People who cannot sign in to Hub or any product anymore.
CREATE TABLE blocked_people (
    person_id  text PRIMARY KEY REFERENCES people (id),
    blocked_by text REFERENCES people (id),
    blocked_at timestamptz NOT NULL DEFAULT now()
);
