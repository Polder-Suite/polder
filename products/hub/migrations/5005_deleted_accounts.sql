-- Organisations that went because their only member deleted their account. The products
-- read this to delete theirs, also when they are away for a long time. Only an id stays.
CREATE TABLE deleted_organisations (
    id         text PRIMARY KEY,
    deleted_at timestamptz NOT NULL DEFAULT now()
);
