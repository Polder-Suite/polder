-- Incidents. The pager does not read these tables. Nothing here has a foreign key
-- to the pager's tables either, because checking one locks the row of an alert,
-- and the worker would then skip that alert.

-- The last number given out in a workspace. It only goes up, so a key is never reused.
CREATE TABLE incident_numbers (
    workspace_id text PRIMARY KEY REFERENCES workspaces (id),
    last         integer NOT NULL
);

CREATE TABLE incidents (
    workspace_id   text NOT NULL REFERENCES workspaces (id),
    -- INC-{number}
    number         integer NOT NULL,
    title          text NOT NULL,
    severity       smallint NOT NULL CHECK (severity BETWEEN 1 AND 4),
    status         text NOT NULL
        CHECK (status IN ('investigating', 'fixing', 'monitoring', 'resolved')),
    services       text[] NOT NULL,
    -- The id of the alert it was declared from. Checked when declaring.
    from_alert     text,
    declared_at    timestamptz NOT NULL,
    declared_by    text NOT NULL,
    declared_actor text NOT NULL,
    resolved_at    timestamptz,
    version        integer NOT NULL DEFAULT 1,
    PRIMARY KEY (workspace_id, number),
    FOREIGN KEY (workspace_id, declared_by) REFERENCES people (workspace_id, key),
    CHECK ((resolved_at IS NOT NULL) = (status = 'resolved'))
);
CREATE UNIQUE INDEX one_open_incident_per_alert ON incidents (workspace_id, from_alert)
    WHERE status <> 'resolved';

CREATE TABLE incident_roles (
    workspace_id    text NOT NULL,
    incident_number integer NOT NULL,
    role            text NOT NULL CHECK (role IN ('lead', 'investigator', 'communication')),
    person_key      text NOT NULL,
    PRIMARY KEY (workspace_id, incident_number, role),
    FOREIGN KEY (workspace_id, incident_number) REFERENCES incidents (workspace_id, number),
    FOREIGN KEY (workspace_id, person_key) REFERENCES people (workspace_id, key)
);

CREATE TABLE incident_follow_ups (
    workspace_id    text NOT NULL,
    incident_number integer NOT NULL,
    -- Counts from 1 in each incident.
    number          integer NOT NULL,
    text            text NOT NULL,
    created_at      timestamptz NOT NULL,
    done_at         timestamptz,
    done_by         text,
    PRIMARY KEY (workspace_id, incident_number, number),
    FOREIGN KEY (workspace_id, incident_number) REFERENCES incidents (workspace_id, number),
    FOREIGN KEY (workspace_id, done_by) REFERENCES people (workspace_id, key)
);

CREATE TABLE incident_timeline (
    -- The order of the entries. Entries of one incident are written one at a time.
    position        bigint GENERATED ALWAYS AS IDENTITY,
    id              text PRIMARY KEY,
    workspace_id    text NOT NULL,
    incident_number integer NOT NULL,
    at              timestamptz NOT NULL,
    kind            text NOT NULL,
    person_key      text NOT NULL,
    actor           text NOT NULL,
    details         jsonb NOT NULL,
    -- The older entry that this one corrects.
    corrects        text REFERENCES incident_timeline (id),
    FOREIGN KEY (workspace_id, incident_number) REFERENCES incidents (workspace_id, number)
);
CREATE INDEX ON incident_timeline (workspace_id, incident_number, position);

CREATE FUNCTION refuse_timeline_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'timeline entries are never changed or removed';
END;
$$;
CREATE TRIGGER incident_timeline_is_permanent BEFORE UPDATE OR DELETE ON incident_timeline
    FOR EACH ROW EXECUTE FUNCTION refuse_timeline_change();
CREATE TRIGGER incident_timeline_is_not_emptied BEFORE TRUNCATE ON incident_timeline
    FOR EACH STATEMENT EXECUTE FUNCTION refuse_timeline_change();
