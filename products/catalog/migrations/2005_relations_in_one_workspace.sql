-- A relation is only between items of one workspace. Those that were not are removed.
DELETE FROM relations r
WHERE (SELECT workspace_id FROM items i
       WHERE i.organisation_id = r.organisation_id AND i.key = r.item)
    IS DISTINCT FROM
      (SELECT workspace_id FROM items i
       WHERE i.organisation_id = r.organisation_id AND i.key = r.target);
