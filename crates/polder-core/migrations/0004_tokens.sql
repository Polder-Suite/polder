-- Seeing, making and revoking API tokens.

ALTER TABLE tokens
    -- Written about once an hour, so it is not exact.
    ADD COLUMN last_used_at timestamptz,
    -- Empty for a session, and for a token from the command line.
    ADD COLUMN made_by text REFERENCES people (id);

-- Every token that was not revoked, without sessions. The permissions are what the
-- token can do now, so this is the only place that decides about that.
CREATE VIEW api_tokens AS
SELECT t.id, t.workspace_id, t.name, t.hash, t.kind, t.person_key, p.name AS person_name,
    -- Never more than the account of the person. Without a limit there are two cases:
    -- the account has all permissions, or there is no account. The second is for a
    -- service, and for people who only exist through the command line.
    CASE WHEN a.permissions IS NULL THEN t.permissions
         ELSE ARRAY(SELECT name FROM unnest(t.permissions) AS name
                    WHERE name = ANY (a.permissions)) END AS permissions,
    m.key AS made_by, t.created_at, t.expires_at, t.last_used_at
FROM tokens t
LEFT JOIN people p ON p.workspace_id = t.workspace_id AND p.key = t.person_key
LEFT JOIN local_accounts a ON a.person_id = p.id
LEFT JOIN people m ON m.id = t.made_by
WHERE NOT t.is_session AND t.revoked_at IS NULL;
