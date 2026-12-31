-- A workspace is an organisation from now on. The shared tables are renamed by
-- polder-core. `database::migrate` knows by the name of this file that the migrations
-- before it use the old names.

ALTER TABLE spaces RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE spaces RENAME CONSTRAINT spaces_workspace_id_fkey
    TO spaces_organisation_id_fkey;

ALTER TABLE pages RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE pages RENAME CONSTRAINT pages_workspace_id_created_by_fkey
    TO pages_organisation_id_created_by_fkey;
ALTER TABLE pages RENAME CONSTRAINT pages_workspace_id_id_key
    TO pages_organisation_id_id_key;
ALTER TABLE pages RENAME CONSTRAINT pages_workspace_id_space_fkey
    TO pages_organisation_id_space_fkey;
ALTER TABLE pages RENAME CONSTRAINT pages_workspace_id_space_id_key
    TO pages_organisation_id_space_id_key;
ALTER TABLE pages RENAME CONSTRAINT pages_workspace_id_space_parent_fkey
    TO pages_organisation_id_space_parent_fkey;
ALTER TABLE pages RENAME CONSTRAINT pages_workspace_id_updated_by_fkey
    TO pages_organisation_id_updated_by_fkey;
ALTER INDEX pages_workspace_id_seq_idx
    RENAME TO pages_organisation_id_seq_idx;
ALTER INDEX pages_workspace_id_space_parent_position_idx
    RENAME TO pages_organisation_id_space_parent_position_idx;

ALTER TABLE suggestions RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE suggestions RENAME CONSTRAINT suggestions_workspace_id_page_fkey
    TO suggestions_organisation_id_page_fkey;
ALTER TABLE suggestions RENAME CONSTRAINT suggestions_workspace_id_page_id_key
    TO suggestions_organisation_id_page_id_key;
ALTER TABLE suggestions RENAME CONSTRAINT suggestions_workspace_id_page_revision_fkey
    TO suggestions_organisation_id_page_revision_fkey;
ALTER INDEX suggestions_workspace_id_page_seq_idx
    RENAME TO suggestions_organisation_id_page_seq_idx;

ALTER TABLE revisions RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE revisions RENAME CONSTRAINT revisions_workspace_id_page_fkey
    TO revisions_organisation_id_page_fkey;
ALTER TABLE revisions RENAME CONSTRAINT revisions_workspace_id_page_suggestion_fkey
    TO revisions_organisation_id_page_suggestion_fkey;

ALTER TABLE passages RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE passages RENAME CONSTRAINT passages_workspace_id_page_fkey
    TO passages_organisation_id_page_fkey;
