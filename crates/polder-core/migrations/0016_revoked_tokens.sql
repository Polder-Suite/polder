-- Hub shows revoked tokens for a while, with the same rule for the permissions.

CREATE VIEW all_api_tokens AS
SELECT t.id, t.organisation_id, t.name, t.hash, t.kind, t.person_key, p.name AS person_name,
    -- Never more than the account of the person. Without a limit there are two cases:
    -- the account has all permissions, or there is no account. The second is for a
    -- service, and for people who only exist through the command line.
    CASE WHEN a.permissions IS NULL THEN t.permissions
         ELSE ARRAY(SELECT name FROM unnest(t.permissions) AS name
                    WHERE name = ANY (a.permissions)) END AS permissions,
    m.key AS made_by, t.created_at, t.expires_at, t.last_used_at, t.workspace_id,
    t.works_here, t.revoked_at
FROM tokens t
LEFT JOIN people p ON p.organisation_id = t.organisation_id AND p.key = t.person_key
LEFT JOIN local_accounts a ON a.person_id = p.id
LEFT JOIN people m ON m.id = t.made_by
WHERE NOT t.is_session;

CREATE OR REPLACE VIEW api_tokens AS
SELECT id, organisation_id, name, hash, kind, person_key, person_name, permissions, made_by,
    created_at, expires_at, last_used_at, workspace_id, works_here
FROM all_api_tokens
WHERE revoked_at IS NULL;
