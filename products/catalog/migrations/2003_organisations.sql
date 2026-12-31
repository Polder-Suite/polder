-- A workspace is an organisation from now on. The shared tables are renamed by
-- polder-core. `database::migrate` knows by the name of this file that the migrations
-- before it use the old names.

ALTER TABLE teams RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE teams RENAME CONSTRAINT teams_workspace_id_fkey
    TO teams_organisation_id_fkey;

ALTER TABLE items RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE items RENAME CONSTRAINT services_workspace_id_fkey
    TO services_organisation_id_fkey;
ALTER TABLE items RENAME CONSTRAINT services_workspace_id_owner_fkey
    TO services_organisation_id_owner_fkey;

ALTER TABLE item_sources RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE item_sources RENAME CONSTRAINT service_sources_workspace_id_owner_fkey
    TO service_sources_organisation_id_owner_fkey;
ALTER TABLE item_sources RENAME CONSTRAINT service_sources_workspace_id_service_fkey
    TO service_sources_organisation_id_service_fkey;
ALTER INDEX service_sources_workspace_id_service_idx
    RENAME TO service_sources_organisation_id_service_idx;

ALTER TABLE relations RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE relations RENAME CONSTRAINT dependencies_workspace_id_needs_fkey
    TO dependencies_organisation_id_needs_fkey;
ALTER TABLE relations RENAME CONSTRAINT dependencies_workspace_id_service_fkey
    TO dependencies_organisation_id_service_fkey;

ALTER TABLE changes RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE changes RENAME CONSTRAINT changes_workspace_id_service_fkey
    TO changes_organisation_id_service_fkey;
ALTER INDEX changes_workspace_id_at_id_idx
    RENAME TO changes_organisation_id_at_id_idx;

ALTER VIEW item_view RENAME COLUMN workspace_id TO organisation_id;
