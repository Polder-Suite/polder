-- Signing in to the products. Which products there are comes from the configuration.

-- Someone is on the way back to a product.
CREATE TABLE sign_in_codes (
    -- SHA-256 of the code.
    hash         bytea PRIMARY KEY,
    client_id    text NOT NULL,
    person_id    text NOT NULL REFERENCES people (id),
    redirect_uri text NOT NULL,
    challenge    text NOT NULL,
    nonce        text NOT NULL,
    expires_at   timestamptz NOT NULL
);

-- The oldest one signs.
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
