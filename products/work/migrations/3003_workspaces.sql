-- A project is in a workspace, and its items follow it. What is here already goes in the
-- workspace that every organisation has.

ALTER TABLE projects ADD COLUMN workspace_id text;
UPDATE projects p SET workspace_id = w.id
FROM workspaces w
WHERE w.organisation_id = p.organisation_id AND w.key = 'general';
ALTER TABLE projects
    ALTER COLUMN workspace_id SET NOT NULL,
    ADD CONSTRAINT projects_workspace_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id);
