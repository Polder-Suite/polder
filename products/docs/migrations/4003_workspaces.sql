-- Spaces are gone: pages are directly in a workspace. Every space becomes a page at the
-- top of the workspace that every organisation has, with the pages of that space under
-- it in the same order. An organisation without spaces gets no pages.

ALTER TABLE pages ADD COLUMN workspace_id text;
UPDATE pages p SET workspace_id = w.id
FROM workspaces w
WHERE w.organisation_id = p.organisation_id AND w.key = 'general';

-- What Docs keeps about a workspace. Without a row nothing is switched on.
CREATE TABLE workspace_settings (
    organisation_id      text NOT NULL,
    workspace_id         text NOT NULL,
    -- Otherwise an agent can only suggest a change to an existing page.
    agents_edit_directly boolean NOT NULL,
    PRIMARY KEY (organisation_id, workspace_id),
    CONSTRAINT workspace_settings_workspace_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id)
);
-- Only when every space had it, so that no agent may do more than before.
INSERT INTO workspace_settings (organisation_id, workspace_id, agents_edit_directly)
SELECT s.organisation_id, w.id, bool_and(s.agents_edit_directly)
FROM spaces s
JOIN workspaces w ON w.organisation_id = s.organisation_id AND w.key = 'general'
GROUP BY s.organisation_id, w.id;

CREATE TEMPORARY TABLE space_pages AS
SELECT s.organisation_id, s.key AS space, w.id AS workspace_id,
       'pag_' || replace(gen_random_uuid()::text, '-', '') AS page,
       s.name AS title,
       regexp_replace(coalesce(s.description, ''), E'\r\n?', E'\n', 'g') AS body,
       (row_number() OVER (PARTITION BY s.organisation_id ORDER BY s.key) - 1)::integer
           AS position
FROM spaces s
JOIN workspaces w ON w.organisation_id = s.organisation_id AND w.key = 'general';

INSERT INTO pages (id, organisation_id, space, workspace_id, title, body, position, kind,
    services, created_actor, created_at, updated_actor, updated_at)
SELECT page, organisation_id, space, workspace_id, title, body, position, 'page', '{}',
    'service', now(), 'service', now()
FROM space_pages ORDER BY organisation_id, position;

-- The pages that were at the top of a space, also the archived ones, keep their place
-- under its page. Moving is a change, so each gets a revision.
UPDATE pages p SET parent = s.page, revision = p.revision + 1, updated_by = NULL,
    updated_actor = 'service', updated_at = now()
FROM space_pages s
WHERE p.organisation_id = s.organisation_id AND p.space = s.space AND p.parent IS NULL
  AND p.id <> s.page;

INSERT INTO revisions (organisation_id, page, revision, action, changed, title, body, parent,
    position, kind, services, note, actor, at)
SELECT p.organisation_id, p.id, p.revision,
    CASE WHEN p.id = s.page THEN 'created' ELSE 'changed' END,
    CASE WHEN p.id = s.page THEN '{}'::text[] ELSE '{parent}'::text[] END,
    p.title, p.body, p.parent, p.position, p.kind, p.services,
    'Spaces became pages', 'service', p.updated_at
FROM space_pages s
JOIN pages p ON p.organisation_id = s.organisation_id
    AND (p.id = s.page OR p.parent = s.page);

-- What search looks through, as one passage. The next change of the page splits it by
-- its headings. The words are split as for every page.
INSERT INTO passages (organisation_id, page, position, text, words)
SELECT organisation_id, page, 0,
    btrim(regexp_replace(body, '\s+', ' ', 'g')),
    setweight(to_tsvector('english',
        translate(regexp_replace(title, '([[:alnum:]])[/._:@-]', '\1 ', 'g'), '/', ' ')), 'A')
    || setweight(to_tsvector('english',
        translate(regexp_replace(body, '([[:alnum:]])[/._:@-]', '\1 ', 'g'), '/', ' ')), 'D')
FROM space_pages;

DROP TABLE space_pages;

ALTER TABLE pages
    DROP CONSTRAINT pages_organisation_id_space_parent_fkey,
    DROP CONSTRAINT pages_organisation_id_space_id_key,
    DROP CONSTRAINT pages_organisation_id_space_fkey;
DROP INDEX pages_organisation_id_space_parent_position_idx;
ALTER TABLE pages
    DROP COLUMN space,
    ALTER COLUMN workspace_id SET NOT NULL,
    ADD CONSTRAINT pages_workspace_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id),
    ADD CONSTRAINT pages_place_key UNIQUE (organisation_id, workspace_id, id);
-- A page and its parent are always in the same workspace. Checked at the end of the
-- transaction, because a page moves together with everything under it.
ALTER TABLE pages
    ADD CONSTRAINT pages_parent_fkey FOREIGN KEY (organisation_id, workspace_id, parent)
        REFERENCES pages (organisation_id, workspace_id, id) DEFERRABLE INITIALLY DEFERRED;
CREATE INDEX pages_tree ON pages (organisation_id, workspace_id, parent, position);

DROP TABLE spaces;
