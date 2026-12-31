-- What was called a workspace is an organisation from now on. The data stays, and ids
-- that start with `wsp_` keep working. Product migrations from before this one use the
-- old names, so `database::migrate` runs those first.

ALTER TABLE people RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE people RENAME CONSTRAINT people_workspace_id_fkey
    TO people_organisation_id_fkey;
ALTER TABLE people RENAME CONSTRAINT people_workspace_id_key_key
    TO people_organisation_id_key_key;

ALTER TABLE tokens RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE tokens RENAME CONSTRAINT tokens_workspace_id_fkey
    TO tokens_organisation_id_fkey;
ALTER TABLE tokens RENAME CONSTRAINT tokens_workspace_id_person_key_fkey
    TO tokens_organisation_id_person_key_fkey;

ALTER TABLE audit_log RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE audit_log RENAME CONSTRAINT audit_log_workspace_id_fkey
    TO audit_log_organisation_id_fkey;
ALTER INDEX audit_log_workspace_id_id_idx
    RENAME TO audit_log_organisation_id_id_idx;

ALTER VIEW api_tokens RENAME COLUMN workspace_id TO organisation_id;

ALTER TABLE hub_workspaces RENAME TO hub_organisations;
ALTER TABLE hub_organisations RENAME COLUMN hub_workspace_id TO hub_organisation_id;
ALTER TABLE hub_organisations RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE hub_organisations RENAME CONSTRAINT hub_workspaces_pkey
    TO hub_organisations_pkey;
ALTER TABLE hub_organisations RENAME CONSTRAINT hub_workspaces_workspace_id_fkey
    TO hub_organisations_organisation_id_fkey;
ALTER TABLE hub_organisations RENAME CONSTRAINT hub_workspaces_workspace_id_key
    TO hub_organisations_organisation_id_key;

ALTER TABLE workspaces RENAME TO organisations;
ALTER TABLE organisations RENAME CONSTRAINT workspaces_name_key
    TO organisations_name_key;
ALTER TABLE organisations RENAME CONSTRAINT workspaces_pkey
    TO organisations_pkey;
