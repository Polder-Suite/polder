-- Who accepted the terms of this installation, when, and which ones. Only on an
-- installation that has them, see `TERMS_URL` and `PRIVACY_URL`.
CREATE TABLE terms_acceptances (
    person_id text PRIMARY KEY REFERENCES people (id) ON DELETE CASCADE,
    terms_url text NOT NULL,
    privacy_url text NOT NULL,
    accepted_at timestamptz NOT NULL DEFAULT now()
);
