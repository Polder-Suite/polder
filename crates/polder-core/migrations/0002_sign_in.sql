-- Signing in with a password in the browser.

-- A session is a token with an end that only works as a cookie. This way the
-- audit log and the idempotency keys treat both the same.
ALTER TABLE tokens
    ADD COLUMN expires_at timestamptz,
    ADD COLUMN is_session boolean NOT NULL DEFAULT false,
    ADD CHECK (NOT is_session OR expires_at IS NOT NULL);

-- People who sign in here, and not through a company login.
CREATE TABLE local_accounts (
    person_id     text PRIMARY KEY REFERENCES people (id),
    -- Argon2id in the PHC format, which includes the salt and the settings.
    password_hash text NOT NULL,
    -- Empty means all permissions of the product, also those of later versions.
    permissions   text[],
    created_at    timestamptz NOT NULL DEFAULT now()
);
