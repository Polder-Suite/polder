CREATE TABLE spaces (
    workspace_id         text NOT NULL REFERENCES workspaces (id),
    key                  text NOT NULL,
    name                 text NOT NULL,
    description          text,
    -- Otherwise an agent can only suggest a change to an existing page.
    agents_edit_directly boolean NOT NULL DEFAULT false,
    version              integer NOT NULL DEFAULT 1,
    PRIMARY KEY (workspace_id, key)
);

CREATE TABLE pages (
    -- The order in which pages were made, and the cursor of lists.
    seq           bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    id            text PRIMARY KEY,
    workspace_id  text NOT NULL,
    space         text NOT NULL,
    title         text NOT NULL,
    -- Markdown, with \n as line ending.
    body          text NOT NULL,
    parent        text,
    -- The place among the pages with the same parent, from 0 and without gaps.
    -- Of an archived page it is the place it had.
    position      integer NOT NULL,
    kind          text NOT NULL CHECK (kind IN ('page', 'runbook')),
    services      text[] NOT NULL,
    revision      integer NOT NULL DEFAULT 1,
    -- Empty for a service.
    created_by    text,
    created_actor text NOT NULL,
    created_at    timestamptz NOT NULL,
    updated_by    text,
    updated_actor text NOT NULL,
    updated_at    timestamptz NOT NULL,
    archived_at   timestamptz,
    UNIQUE (workspace_id, id),
    UNIQUE (workspace_id, space, id),
    CHECK (parent <> id),
    FOREIGN KEY (workspace_id, space) REFERENCES spaces (workspace_id, key),
    FOREIGN KEY (workspace_id, space, parent) REFERENCES pages (workspace_id, space, id),
    FOREIGN KEY (workspace_id, created_by) REFERENCES people (workspace_id, key),
    FOREIGN KEY (workspace_id, updated_by) REFERENCES people (workspace_id, key)
);
CREATE INDEX ON pages (workspace_id, seq DESC);
CREATE INDEX ON pages (workspace_id, space, parent, position);
CREATE INDEX runbooks ON pages (workspace_id, seq DESC)
    WHERE kind = 'runbook' AND archived_at IS NULL;

CREATE TABLE suggestions (
    seq               bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    id                text PRIMARY KEY,
    workspace_id      text NOT NULL,
    page              text NOT NULL,
    -- The revision that the writer had read.
    revision          integer NOT NULL,
    edits             jsonb NOT NULL,
    note              text,
    state             text NOT NULL DEFAULT 'open'
        CHECK (state IN ('open', 'accepted', 'rejected')),
    person_key        text,
    actor             text NOT NULL,
    created_at        timestamptz NOT NULL,
    decided_by        text,
    decided_at        timestamptz,
    decision_note     text,
    -- The revision that accepting it made.
    accepted_revision integer,
    UNIQUE (workspace_id, page, id),
    FOREIGN KEY (workspace_id, page) REFERENCES pages (workspace_id, id),
    CHECK ((state = 'open') = (decided_at IS NULL)),
    CHECK ((state = 'accepted') = (accepted_revision IS NOT NULL))
);
CREATE INDEX ON suggestions (workspace_id, page, seq DESC);
CREATE INDEX open_suggestions ON suggestions (workspace_id, seq DESC) WHERE state = 'open';

-- The whole page after every change, the first one included.
CREATE TABLE revisions (
    workspace_id  text NOT NULL,
    page          text NOT NULL,
    revision      integer NOT NULL,
    action        text NOT NULL CHECK (action IN
        ('created', 'changed', 'suggestion_accepted', 'restored', 'archived', 'unarchived')),
    -- The names of the fields that are not the same as in the revision before.
    changed       text[] NOT NULL,
    title         text NOT NULL,
    body          text NOT NULL,
    parent        text,
    position      integer NOT NULL,
    kind          text NOT NULL,
    services      text[] NOT NULL,
    note          text,
    suggestion    text,
    restored_from integer,
    person_key    text,
    actor         text NOT NULL,
    at            timestamptz NOT NULL,
    PRIMARY KEY (workspace_id, page, revision),
    FOREIGN KEY (workspace_id, page) REFERENCES pages (workspace_id, id),
    FOREIGN KEY (workspace_id, page, suggestion) REFERENCES suggestions (workspace_id, page, id)
);
ALTER TABLE suggestions ADD FOREIGN KEY (workspace_id, page, revision)
    REFERENCES revisions (workspace_id, page, revision);

CREATE FUNCTION refuse_history_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'history is never changed or removed';
END;
$$;
CREATE TRIGGER revisions_are_permanent BEFORE UPDATE OR DELETE ON revisions
    FOR EACH ROW EXECUTE FUNCTION refuse_history_change();
CREATE TRIGGER revisions_are_not_emptied BEFORE TRUNCATE ON revisions
    FOR EACH STATEMENT EXECUTE FUNCTION refuse_history_change();

-- What search looks through: the current text of every page, one row per
-- heading. Made from pages.body in the same transaction as the page.
CREATE TABLE passages (
    workspace_id text NOT NULL,
    page         text NOT NULL,
    position     integer NOT NULL,
    -- Both empty for the text before the first heading.
    heading      text,
    anchor       text,
    -- Without Markdown marks, for the excerpt.
    text         text NOT NULL,
    -- Weight A is the title of the page, B the headings and D the text. English,
    -- see docs/api-design.md for why.
    words        tsvector NOT NULL,
    PRIMARY KEY (workspace_id, page, position),
    FOREIGN KEY (workspace_id, page) REFERENCES pages (workspace_id, id)
);
CREATE INDEX ON passages USING gin (words);
