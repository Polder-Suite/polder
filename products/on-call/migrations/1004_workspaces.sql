-- Schedules and escalation policies are in a workspace. An alert copies that of the
-- policy that handles it, and an incident that of its alert or the one given. Both are
-- empty when there is none. What was here is in the workspace every organisation has.

ALTER TABLE schedules ADD COLUMN workspace_id text;
UPDATE schedules s SET workspace_id = w.id
FROM workspaces w
WHERE w.organisation_id = s.organisation_id AND w.key = 'general';
ALTER TABLE schedules
    ALTER COLUMN workspace_id SET NOT NULL,
    ADD CONSTRAINT schedules_workspace_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id);

ALTER TABLE escalation_policies ADD COLUMN workspace_id text;
UPDATE escalation_policies p SET workspace_id = w.id
FROM workspaces w
WHERE w.organisation_id = p.organisation_id AND w.key = 'general';
ALTER TABLE escalation_policies
    ALTER COLUMN workspace_id SET NOT NULL,
    ADD CONSTRAINT escalation_policies_workspace_fkey
        FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id);

-- An alert that has steps was handled by a policy, and all of those are in general.
ALTER TABLE alerts ADD COLUMN workspace_id text;
UPDATE alerts a SET workspace_id = w.id
FROM workspaces w
WHERE w.organisation_id = a.organisation_id AND w.key = 'general'
  AND jsonb_array_length(a.steps) > 0;
ALTER TABLE alerts
    ADD CONSTRAINT alerts_workspace_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id);

ALTER TABLE incidents ADD COLUMN workspace_id text;
UPDATE incidents i SET workspace_id = a.workspace_id
FROM alerts a
WHERE a.organisation_id = i.organisation_id AND a.id = i.from_alert;
ALTER TABLE incidents
    ADD CONSTRAINT incidents_workspace_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id);
