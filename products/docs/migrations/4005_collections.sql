-- A workspace has collections, and every page is in one of them. The pages that are
-- there go into one collection per workspace.

CREATE TABLE collections (
    id              text PRIMARY KEY,
    organisation_id text NOT NULL,
    workspace_id    text NOT NULL,
    name            text NOT NULL,
    created_at      timestamptz NOT NULL,
    CONSTRAINT collections_place_key UNIQUE (organisation_id, workspace_id, id),
    CONSTRAINT collections_workspace_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id)
);
CREATE UNIQUE INDEX collections_name ON collections (organisation_id, workspace_id, lower(name));

INSERT INTO collections (id, organisation_id, workspace_id, name, created_at)
SELECT 'col_' || replace(gen_random_uuid()::text, '-', ''), organisation_id, workspace_id,
    'General', now()
FROM (SELECT DISTINCT organisation_id, workspace_id FROM pages) p;

ALTER TABLE pages ADD COLUMN collection_id text;
UPDATE pages p SET collection_id = c.id
FROM collections c
WHERE c.organisation_id = p.organisation_id AND c.workspace_id = p.workspace_id;

-- A page and its parent are always in the same collection.
ALTER TABLE pages
    ALTER COLUMN collection_id SET NOT NULL,
    ADD CONSTRAINT pages_collection_fkey FOREIGN KEY (organisation_id, workspace_id, collection_id)
        REFERENCES collections (organisation_id, workspace_id, id),
    ADD CONSTRAINT pages_collection_key UNIQUE (organisation_id, collection_id, id),
    DROP CONSTRAINT pages_parent_fkey,
    ADD CONSTRAINT pages_parent_fkey FOREIGN KEY (organisation_id, collection_id, parent)
        REFERENCES pages (organisation_id, collection_id, id) DEFERRABLE INITIALLY DEFERRED;
DROP INDEX pages_tree;
CREATE INDEX pages_tree ON pages (organisation_id, collection_id, parent, position);
