-- Every item is in a workspace. What was here is in the workspace every organisation
-- has. Keys stay unique in the whole organisation, and so do relations across
-- workspaces.

ALTER TABLE items ADD COLUMN workspace_id text;
UPDATE items i SET workspace_id = w.id
FROM workspaces w
WHERE w.organisation_id = i.organisation_id AND w.key = 'general';
ALTER TABLE items
    ALTER COLUMN workspace_id SET NOT NULL,
    ADD CONSTRAINT items_workspace_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id);

-- As it was, with the workspace at the end.
CREATE OR REPLACE VIEW item_view AS
SELECT i.organisation_id, i.key, i.version,
       coalesce(i.name, found.name, i.key) AS name,
       coalesce(i.description, found.description) AS description,
       coalesce(i.owner, found.owner) AS owner,
       coalesce(i.kind, found.kind, 'service') AS kind,
       -- Property by property. The right side of || wins.
       coalesce(merged.properties, '{}') || i.properties AS properties,
       i.lifecycle,
       NOT i.by_hand AND coalesce(found.missing, false) AS missing,
       i.workspace_id,
       (SELECT w.key FROM workspaces w WHERE w.id = i.workspace_id) AS workspace
FROM items i
LEFT JOIN LATERAL (
    SELECT (array_agg(f.name ORDER BY f.missing, f.source)
                FILTER (WHERE f.name IS NOT NULL))[1] AS name,
           (array_agg(f.description ORDER BY f.missing, f.source)
                FILTER (WHERE f.description IS NOT NULL))[1] AS description,
           (array_agg(f.owner ORDER BY f.missing, f.source)
                FILTER (WHERE f.owner IS NOT NULL))[1] AS owner,
           (array_agg(f.kind ORDER BY f.missing, f.source)
                FILTER (WHERE f.kind IS NOT NULL))[1] AS kind,
           bool_and(f.missing) AS missing
    FROM item_sources f
    WHERE f.organisation_id = i.organisation_id AND f.item = i.key
) found ON true
LEFT JOIN LATERAL (
    -- The last value of a key stays, so the source that wins comes last.
    SELECT jsonb_object_agg(p.key, p.value ORDER BY f.missing DESC, f.source DESC) AS properties
    FROM item_sources f, jsonb_each(f.properties) p
    WHERE f.organisation_id = i.organisation_id AND f.item = i.key
) merged ON true;
