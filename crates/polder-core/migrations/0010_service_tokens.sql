-- A token of a service is of one workspace, and reads and changes only that one. In Hub
-- it is not looked at.

ALTER TABLE tokens ADD COLUMN workspace_id text;
UPDATE tokens t SET workspace_id = (
    SELECT w.id FROM workspaces w WHERE w.organisation_id = t.organisation_id
    ORDER BY w.archived_at IS NOT NULL, w.created_at, w.id LIMIT 1)
WHERE t.kind = 'service';
ALTER TABLE tokens
    ADD CONSTRAINT tokens_in_workspace_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id),
    ADD CONSTRAINT tokens_workspace_of_a_service CHECK (workspace_id IS NULL OR kind = 'service');

CREATE OR REPLACE VIEW api_tokens AS
SELECT t.id, t.organisation_id, t.name, t.hash, t.kind, t.person_key, p.name AS person_name,
    CASE WHEN a.permissions IS NULL THEN t.permissions
         ELSE ARRAY(SELECT name FROM unnest(t.permissions) AS name
                    WHERE name = ANY (a.permissions)) END AS permissions,
    m.key AS made_by, t.created_at, t.expires_at, t.last_used_at, t.workspace_id
FROM tokens t
LEFT JOIN people p ON p.organisation_id = t.organisation_id AND p.key = t.person_key
LEFT JOIN local_accounts a ON a.person_id = p.id
LEFT JOIN people m ON m.id = t.made_by
WHERE NOT t.is_session AND t.revoked_at IS NULL;
