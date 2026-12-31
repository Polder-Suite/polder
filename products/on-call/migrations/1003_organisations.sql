-- A workspace is an organisation from now on. The shared tables are renamed by
-- polder-core. `database::migrate` knows by the name of this file that the migrations
-- before it use the old names.

ALTER TABLE schedules RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE schedules RENAME CONSTRAINT schedules_workspace_id_fkey
    TO schedules_organisation_id_fkey;

ALTER TABLE overrides RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE overrides RENAME CONSTRAINT overrides_workspace_id_person_key_fkey
    TO overrides_organisation_id_person_key_fkey;
ALTER TABLE overrides RENAME CONSTRAINT overrides_workspace_id_schedule_id_fkey
    TO overrides_organisation_id_schedule_id_fkey;
ALTER INDEX overrides_workspace_id_schedule_id_ends_at_idx
    RENAME TO overrides_organisation_id_schedule_id_ends_at_idx;

ALTER TABLE escalation_policies RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE escalation_policies RENAME CONSTRAINT escalation_policies_workspace_id_fkey
    TO escalation_policies_organisation_id_fkey;

ALTER TABLE service_policies RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE service_policies RENAME CONSTRAINT service_policies_workspace_id_policy_id_fkey
    TO service_policies_organisation_id_policy_id_fkey;

ALTER TABLE alerts RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE alerts RENAME CONSTRAINT alerts_workspace_id_acknowledged_by_fkey
    TO alerts_organisation_id_acknowledged_by_fkey;
ALTER TABLE alerts RENAME CONSTRAINT alerts_workspace_id_fkey
    TO alerts_organisation_id_fkey;
ALTER INDEX alerts_workspace_id_id_idx
    RENAME TO alerts_organisation_id_id_idx;

ALTER TABLE events RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE events RENAME CONSTRAINT events_workspace_id_fkey
    TO events_organisation_id_fkey;
ALTER INDEX events_workspace_id_id_idx
    RENAME TO events_organisation_id_id_idx;

ALTER TABLE pages RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE pages RENAME CONSTRAINT pages_workspace_id_person_key_fkey
    TO pages_organisation_id_person_key_fkey;

ALTER TABLE incident_numbers RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE incident_numbers RENAME CONSTRAINT incident_numbers_workspace_id_fkey
    TO incident_numbers_organisation_id_fkey;

ALTER TABLE incidents RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE incidents RENAME CONSTRAINT incidents_workspace_id_declared_by_fkey
    TO incidents_organisation_id_declared_by_fkey;
ALTER TABLE incidents RENAME CONSTRAINT incidents_workspace_id_fkey
    TO incidents_organisation_id_fkey;

ALTER TABLE incident_roles RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE incident_roles RENAME CONSTRAINT incident_roles_workspace_id_incident_number_fkey
    TO incident_roles_organisation_id_incident_number_fkey;
ALTER TABLE incident_roles RENAME CONSTRAINT incident_roles_workspace_id_person_key_fkey
    TO incident_roles_organisation_id_person_key_fkey;

ALTER TABLE incident_follow_ups RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE incident_follow_ups RENAME CONSTRAINT incident_follow_ups_workspace_id_done_by_fkey
    TO incident_follow_ups_organisation_id_done_by_fkey;
ALTER TABLE incident_follow_ups RENAME CONSTRAINT incident_follow_ups_workspace_id_incident_number_fkey
    TO incident_follow_ups_organisation_id_incident_number_fkey;

ALTER TABLE incident_timeline RENAME COLUMN workspace_id TO organisation_id;
ALTER TABLE incident_timeline RENAME CONSTRAINT incident_timeline_workspace_id_incident_number_fkey
    TO incident_timeline_organisation_id_incident_number_fkey;
ALTER INDEX incident_timeline_workspace_id_incident_number_position_idx
    RENAME TO incident_timeline_organisation_id_incident_number_position_idx;
