-- Every alert and every incident is in exactly one workspace, and nothing connects two.
-- Each workspace has its own default policy and says for itself which policy handles a
-- service.

-- What had no workspace goes to the oldest one that is not archived, or else the oldest.
-- An incident with an alert is where that alert is.
UPDATE alerts a SET workspace_id = (
    SELECT w.id FROM workspaces w WHERE w.organisation_id = a.organisation_id
    ORDER BY w.archived_at IS NOT NULL, w.created_at, w.id LIMIT 1)
WHERE a.workspace_id IS NULL;
UPDATE incidents i SET workspace_id = a.workspace_id
FROM alerts a
WHERE a.organisation_id = i.organisation_id AND a.id = i.from_alert;
UPDATE incidents i SET workspace_id = (
    SELECT w.id FROM workspaces w WHERE w.organisation_id = i.organisation_id
    ORDER BY w.archived_at IS NOT NULL, w.created_at, w.id LIMIT 1)
WHERE i.workspace_id IS NULL;
ALTER TABLE alerts ALTER COLUMN workspace_id SET NOT NULL;
ALTER TABLE incidents ALTER COLUMN workspace_id SET NOT NULL;

-- The database keeps an incident and its alert in one workspace.
ALTER TABLE alerts ADD CONSTRAINT alerts_in_workspace UNIQUE (organisation_id, id, workspace_id);
ALTER TABLE incidents ADD CONSTRAINT incidents_alert_in_workspace_fkey
    FOREIGN KEY (organisation_id, from_alert, workspace_id)
    REFERENCES alerts (organisation_id, id, workspace_id);

-- Two workspaces can use the same service and key for their own alerts.
DROP INDEX one_open_alert;
CREATE UNIQUE INDEX one_open_alert ON alerts (organisation_id, workspace_id, service, dedup_key)
    WHERE status <> 'resolved';

DROP INDEX one_default_policy;
CREATE UNIQUE INDEX one_default_policy ON escalation_policies (organisation_id, workspace_id)
    WHERE is_default;

ALTER TABLE escalation_policies
    ADD CONSTRAINT escalation_policies_in_workspace UNIQUE (organisation_id, id, workspace_id);
ALTER TABLE service_policies ADD COLUMN workspace_id text;
UPDATE service_policies s SET workspace_id = p.workspace_id
FROM escalation_policies p
WHERE p.organisation_id = s.organisation_id AND p.id = s.policy_id;
ALTER TABLE service_policies
    ALTER COLUMN workspace_id SET NOT NULL,
    DROP CONSTRAINT service_policies_pkey,
    ADD PRIMARY KEY (organisation_id, workspace_id, service),
    DROP CONSTRAINT service_policies_organisation_id_policy_id_fkey,
    -- Checked at the end, because a policy that moves takes its services along.
    ADD CONSTRAINT service_policies_policy_fkey
        FOREIGN KEY (organisation_id, policy_id, workspace_id)
        REFERENCES escalation_policies (organisation_id, id, workspace_id)
        DEFERRABLE INITIALLY DEFERRED,
    ADD CONSTRAINT service_policies_in_workspace_fkey
        FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id);
