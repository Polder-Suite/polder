-- Services and every other thing become items in one table, with a kind,
-- properties, a lifecycle and typed relations between them.

DROP VIEW service_view;

ALTER TABLE services RENAME TO items;
ALTER TABLE items
    -- Empty when nobody set it. A source may fill it in, and otherwise it is a service.
    ADD COLUMN kind text CHECK (kind IN ('service', 'server', 'cluster', 'database', 'queue',
        'storage', 'domain', 'certificate', 'vendor', 'other')),
    ADD COLUMN properties jsonb NOT NULL DEFAULT '{}',
    -- Only people set it.
    ADD COLUMN lifecycle text NOT NULL DEFAULT 'live'
        CHECK (lifecycle IN ('planned', 'live', 'retired'));

-- What people added until now is a service because they said so. No source may change that.
UPDATE items SET kind = 'service' WHERE by_hand;

ALTER TABLE service_sources RENAME TO item_sources;
ALTER TABLE item_sources RENAME COLUMN service TO item;
ALTER TABLE item_sources
    ADD COLUMN kind text CHECK (kind IN ('service', 'server', 'cluster', 'database', 'queue',
        'storage', 'domain', 'certificate', 'vendor', 'other')),
    ADD COLUMN properties jsonb NOT NULL DEFAULT '{}';
-- Until now a source could only report services.
UPDATE item_sources SET kind = 'service';

-- `item` points to `target`, for example "web needs payments".
ALTER TABLE dependencies RENAME TO relations;
ALTER TABLE relations RENAME COLUMN service TO item;
ALTER TABLE relations RENAME COLUMN needs TO target;
ALTER TABLE relations
    ADD COLUMN type text NOT NULL DEFAULT 'needs'
        CHECK (type IN ('needs', 'runs_on', 'stored_in', 'part_of')),
    DROP CONSTRAINT dependencies_known_from_check,
    DROP CONSTRAINT dependencies_pkey;
ALTER TABLE relations
    ALTER COLUMN type DROP DEFAULT,
    ADD PRIMARY KEY (workspace_id, item, type, target, source),
    -- A source sees `needs` as traffic, and finds the other types in another way.
    ADD CHECK (known_from = 'declared'
        OR known_from = CASE type WHEN 'needs' THEN 'traffic' ELSE 'found' END);

-- Both combined: people win from machines. When sources disagree, one that still
-- sees the item wins, and then the first by name.
CREATE VIEW item_view AS
SELECT i.workspace_id, i.key, i.version,
       coalesce(i.name, found.name, i.key) AS name,
       coalesce(i.description, found.description) AS description,
       coalesce(i.owner, found.owner) AS owner,
       coalesce(i.kind, found.kind, 'service') AS kind,
       -- Property by property. The right side of || wins.
       coalesce(merged.properties, '{}') || i.properties AS properties,
       i.lifecycle,
       NOT i.by_hand AND coalesce(found.missing, false) AS missing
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
    WHERE f.workspace_id = i.workspace_id AND f.item = i.key
) found ON true
LEFT JOIN LATERAL (
    -- The last value of a key stays, so the source that wins comes last.
    SELECT jsonb_object_agg(p.key, p.value ORDER BY f.missing DESC, f.source DESC) AS properties
    FROM item_sources f, jsonb_each(f.properties) p
    WHERE f.workspace_id = i.workspace_id AND f.item = i.key
) merged ON true;
