-- Places for work inside an organisation. Hub owns them, and every product keeps a copy.

CREATE TABLE workspaces (
    id              text PRIMARY KEY,
    organisation_id text NOT NULL REFERENCES organisations (id),
    -- Unique in the organisation and never changed.
    key             text NOT NULL,
    name            text NOT NULL,
    -- The id in Hub. Empty in Hub itself, and in a product for the workspace it made
    -- itself until the list of Hub came in.
    hub_id          text UNIQUE,
    archived_at     timestamptz,
    -- Goes up with every change in Hub, so that an older answer changes nothing.
    version         bigint NOT NULL DEFAULT 1,
    created_at      timestamptz NOT NULL DEFAULT now(),
    UNIQUE (organisation_id, key),
    -- What product tables refer to, so that nothing points into another organisation.
    UNIQUE (organisation_id, id)
);

-- Every organisation has a workspace from the start, however it is made.
CREATE FUNCTION add_first_workspace() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO workspaces (id, organisation_id, key, name)
    VALUES ('wsk_' || replace(gen_random_uuid()::text, '-', ''), NEW.id, 'general', 'General');
    RETURN NEW;
END;
$$;
CREATE TRIGGER organisations_have_a_workspace AFTER INSERT ON organisations
    FOR EACH ROW EXECUTE FUNCTION add_first_workspace();

INSERT INTO workspaces (id, organisation_id, key, name)
SELECT 'wsk_' || replace(gen_random_uuid()::text, '-', ''), id, 'general', 'General'
FROM organisations;
