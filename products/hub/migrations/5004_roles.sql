-- Who is in which workspace from now on. Nobody loses anything: everybody of an
-- organisation becomes a member of every workspace there.
INSERT INTO workspace_members (organisation_id, workspace_id, subject, role)
SELECT w.organisation_id, w.id, p.id, 'member'
FROM workspaces w JOIN people p ON p.organisation_id = w.organisation_id;

-- The workspaces that an open invitation makes someone a member of.
CREATE TABLE invitation_workspaces (
    person_id       text NOT NULL REFERENCES sign_in_links (person_id) ON DELETE CASCADE,
    organisation_id text NOT NULL,
    workspace_id    text NOT NULL,
    PRIMARY KEY (person_id, workspace_id),
    CONSTRAINT invitation_workspaces_of_fkey FOREIGN KEY (organisation_id, workspace_id)
        REFERENCES workspaces (organisation_id, id)
);
