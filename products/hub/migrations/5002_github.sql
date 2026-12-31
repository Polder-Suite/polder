-- Who signs in to Hub with GitHub. Only the number says who someone is, because a
-- login can change and be taken by somebody else.
CREATE TABLE github_accounts (
    github_id  bigint PRIMARY KEY,
    person_id  text NOT NULL UNIQUE REFERENCES people (id),
    -- As it was at the last sign-in, only to show it.
    login      text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
