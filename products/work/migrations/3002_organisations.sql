-- A workspace is an organisation from now on. The shared tables are renamed by
-- polder-core. `database::migrate` knows by the name of this file that the migrations
-- before it use the old names.

ALTER TABLE projects RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE projects RENAME CONSTRAINT projects_workspace_id_fkey
    TO projects_organisation_id_fkey;

ALTER TABLE statuses RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE statuses RENAME CONSTRAINT statuses_workspace_id_project_fkey
    TO statuses_organisation_id_project_fkey;
ALTER TABLE statuses RENAME CONSTRAINT statuses_workspace_id_project_id_key
    TO statuses_organisation_id_project_id_key;

ALTER TABLE cycles RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE cycles RENAME CONSTRAINT cycles_workspace_id_project_fkey
    TO cycles_organisation_id_project_fkey;
ALTER TABLE cycles RENAME CONSTRAINT cycles_workspace_id_project_id_key
    TO cycles_organisation_id_project_id_key;

ALTER TABLE items RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE items RENAME CONSTRAINT items_workspace_id_assignee_fkey
    TO items_organisation_id_assignee_fkey;
ALTER TABLE items RENAME CONSTRAINT items_workspace_id_created_by_fkey
    TO items_organisation_id_created_by_fkey;
ALTER TABLE items RENAME CONSTRAINT items_workspace_id_project_cycle_fkey
    TO items_organisation_id_project_cycle_fkey;
ALTER TABLE items RENAME CONSTRAINT items_workspace_id_project_fkey
    TO items_organisation_id_project_fkey;
ALTER TABLE items RENAME CONSTRAINT items_workspace_id_project_status_fkey
    TO items_organisation_id_project_status_fkey;
ALTER INDEX items_workspace_id_seq_idx
    RENAME TO items_organisation_id_seq_idx;

ALTER TABLE comments RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE comments RENAME CONSTRAINT comments_workspace_id_project_number_fkey
    TO comments_organisation_id_project_number_fkey;
ALTER INDEX comments_workspace_id_project_number_position_idx
    RENAME TO comments_organisation_id_project_number_position_idx;

ALTER TABLE item_history RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE item_history RENAME CONSTRAINT item_history_workspace_id_fkey
    TO item_history_organisation_id_fkey;
ALTER INDEX item_history_workspace_id_project_number_position_idx
    RENAME TO item_history_organisation_id_project_number_position_idx;
