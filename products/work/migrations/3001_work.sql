CREATE TABLE projects (
    workspace_id text NOT NULL REFERENCES workspaces (id),
    key          text NOT NULL,
    name         text NOT NULL,
    -- The last item number given out. It only goes up, so a key is never reused.
    last_item    integer NOT NULL DEFAULT 0,
    version      integer NOT NULL DEFAULT 1,
    PRIMARY KEY (workspace_id, key)
);

CREATE TABLE statuses (
    id           text PRIMARY KEY,
    workspace_id text NOT NULL,
    project      text NOT NULL,
    name         text NOT NULL,
    grp          text NOT NULL CHECK (grp IN ('todo', 'doing', 'done')),
    position     integer NOT NULL,
    UNIQUE (workspace_id, project, id),
    FOREIGN KEY (workspace_id, project) REFERENCES projects (workspace_id, key)
);

CREATE TABLE cycles (
    id           text PRIMARY KEY,
    workspace_id text NOT NULL,
    project      text NOT NULL,
    name         text NOT NULL,
    goal         text,
    starts_on    date NOT NULL,
    ends_on      date NOT NULL CHECK (ends_on >= starts_on),
    state        text NOT NULL DEFAULT 'planned'
        CHECK (state IN ('planned', 'active', 'completed')),
    completed_at timestamptz,
    version      integer NOT NULL DEFAULT 1,
    UNIQUE (workspace_id, project, id),
    FOREIGN KEY (workspace_id, project) REFERENCES projects (workspace_id, key),
    CHECK ((completed_at IS NOT NULL) = (state = 'completed'))
);
CREATE UNIQUE INDEX one_active_cycle_per_project ON cycles (workspace_id, project)
    WHERE state = 'active';

CREATE TABLE items (
    -- The order in which items were made, and the cursor of lists.
    seq           bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    workspace_id  text NOT NULL,
    project       text NOT NULL,
    -- {project}-{number}
    number        integer NOT NULL,
    type          text NOT NULL CHECK (type IN ('task', 'bug', 'story')),
    title         text NOT NULL,
    description   text,
    priority      text NOT NULL CHECK (priority IN ('urgent', 'high', 'medium', 'low')),
    assignee      text,
    services      text[] NOT NULL,
    cycle         text,
    status        text NOT NULL,
    -- The order within a status. Lower comes first.
    rank          bigint NOT NULL,
    -- Empty for a service.
    created_by    text,
    created_actor text NOT NULL,
    created_at    timestamptz NOT NULL,
    updated_at    timestamptz NOT NULL,
    version       integer NOT NULL DEFAULT 1,
    PRIMARY KEY (workspace_id, project, number),
    -- Deferred, so that a whole column can be numbered again in one statement.
    CONSTRAINT one_item_per_place UNIQUE (workspace_id, project, status, rank)
        DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (workspace_id, project) REFERENCES projects (workspace_id, key),
    FOREIGN KEY (workspace_id, project, status)
        REFERENCES statuses (workspace_id, project, id),
    FOREIGN KEY (workspace_id, project, cycle)
        REFERENCES cycles (workspace_id, project, id),
    FOREIGN KEY (workspace_id, assignee) REFERENCES people (workspace_id, key),
    FOREIGN KEY (workspace_id, created_by) REFERENCES people (workspace_id, key)
);
CREATE INDEX ON items (workspace_id, seq DESC);

CREATE TABLE comments (
    position     bigint GENERATED ALWAYS AS IDENTITY,
    id           text PRIMARY KEY,
    workspace_id text NOT NULL,
    project      text NOT NULL,
    number       integer NOT NULL,
    text         text NOT NULL,
    -- Empty for a service.
    person_key   text,
    actor        text NOT NULL,
    created_at   timestamptz NOT NULL,
    FOREIGN KEY (workspace_id, project, number)
        REFERENCES items (workspace_id, project, number) ON DELETE CASCADE
);
CREATE INDEX ON comments (workspace_id, project, number, position);

-- No foreign key to items: the history stays when an item is deleted.
CREATE TABLE item_history (
    position     bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    workspace_id text NOT NULL REFERENCES workspaces (id),
    project      text NOT NULL,
    number       integer NOT NULL,
    at           timestamptz NOT NULL,
    person_key   text,
    actor        text NOT NULL,
    kind         text NOT NULL,
    changes      jsonb NOT NULL
);
CREATE INDEX ON item_history (workspace_id, project, number, position);

CREATE FUNCTION refuse_history_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'history is never changed or removed';
END;
$$;
CREATE TRIGGER item_history_is_permanent BEFORE UPDATE OR DELETE ON item_history
    FOR EACH ROW EXECUTE FUNCTION refuse_history_change();
CREATE TRIGGER item_history_is_not_emptied BEFORE TRUNCATE ON item_history
    FOR EACH STATEMENT EXECUTE FUNCTION refuse_history_change();
