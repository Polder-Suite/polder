INSERT INTO workspaces (id, name) VALUES ('wsp_1', 'acme');
INSERT INTO people (id, workspace_id, key, name) VALUES
    ('per_1', 'wsp_1', 'noor', 'Noor'), ('per_2', 'wsp_1', 'eva', 'Eva'),
    ('per_3', 'wsp_1', 'tom', 'Tom');
INSERT INTO local_accounts (person_id, password_hash, permissions)
SELECT id, '$argon2id$v=19$m=19456,t=2,p=1$gFjTbzcqek0GWE4rpwdsLg$IEMbcjBMxFGCjMpzzit5imeGYxekuGonlndLSOI2VIo',
    CASE key WHEN 'eva' THEN '{people:read}'::text[] END
FROM people WHERE key <> 'tom';
INSERT INTO tokens (id, workspace_id, name, hash, kind, person_key, permissions, is_session,
    expires_at)
VALUES
    ('tok_1', 'wsp_1', 'Browser session', sha256('session'), 'person', 'noor', '{people:read}',
        true, now() + interval '1 day'),
    ('tok_2', 'wsp_1', 'script', sha256('token'), 'agent', 'eva', '{people:read}', false, NULL);
INSERT INTO sign_in_links (person_id, hash, is_reset, permissions, made_by, expires_at)
VALUES ('per_3', sha256('invitation'), false, '{people:read}', 'per_1', now() + interval '1 day');
INSERT INTO audit_log (workspace_id, token_id, actor_kind, person_key, action, target, details)
VALUES ('wsp_1', 'tok_1', 'person', 'noor', 'person.saved', 'tom', '{}');
