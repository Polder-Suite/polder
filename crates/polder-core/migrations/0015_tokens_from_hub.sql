-- Hub makes API tokens, and one token can work on several products. A product keeps a
-- copy of those that are for it.

ALTER TABLE tokens
    -- In a product: copied from Hub, which decides whether it still works.
    ADD COLUMN from_hub boolean NOT NULL DEFAULT false,
    -- False for a token of Hub that is only for products.
    ADD COLUMN works_here boolean NOT NULL DEFAULT true;

-- The tokens that a product made itself stop working. Hub has no organisations here.
UPDATE tokens SET revoked_at = now()
WHERE NOT is_session AND revoked_at IS NULL
  AND organisation_id IN (SELECT organisation_id FROM hub_organisations);

CREATE OR REPLACE VIEW api_tokens AS
SELECT t.id, t.organisation_id, t.name, t.hash, t.kind, t.person_key, p.name AS person_name,
    CASE WHEN a.permissions IS NULL THEN t.permissions
         ELSE ARRAY(SELECT name FROM unnest(t.permissions) AS name
                    WHERE name = ANY (a.permissions)) END AS permissions,
    m.key AS made_by, t.created_at, t.expires_at, t.last_used_at, t.workspace_id,
    t.works_here
FROM tokens t
LEFT JOIN people p ON p.organisation_id = t.organisation_id AND p.key = t.person_key
LEFT JOIN local_accounts a ON a.person_id = p.id
LEFT JOIN people m ON m.id = t.made_by
WHERE NOT t.is_session AND t.revoked_at IS NULL;
