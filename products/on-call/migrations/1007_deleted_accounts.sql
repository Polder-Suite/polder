-- A person who deletes their account gets a new key. See `polder_core::erasure`.

ALTER TABLE overrides
    DROP CONSTRAINT overrides_organisation_id_person_key_fkey,
    ADD CONSTRAINT overrides_organisation_id_person_key_fkey
        FOREIGN KEY (organisation_id, person_key) REFERENCES people (organisation_id, key)
        ON UPDATE CASCADE;
ALTER TABLE alerts
    DROP CONSTRAINT alerts_organisation_id_acknowledged_by_fkey,
    ADD CONSTRAINT alerts_organisation_id_acknowledged_by_fkey
        FOREIGN KEY (organisation_id, acknowledged_by) REFERENCES people (organisation_id, key)
        ON UPDATE CASCADE;
ALTER TABLE pages
    DROP CONSTRAINT pages_organisation_id_person_key_fkey,
    ADD CONSTRAINT pages_organisation_id_person_key_fkey
        FOREIGN KEY (organisation_id, person_key) REFERENCES people (organisation_id, key)
        ON UPDATE CASCADE;
ALTER TABLE incidents
    DROP CONSTRAINT incidents_organisation_id_declared_by_fkey,
    ADD CONSTRAINT incidents_organisation_id_declared_by_fkey
        FOREIGN KEY (organisation_id, declared_by) REFERENCES people (organisation_id, key)
        ON UPDATE CASCADE;
ALTER TABLE incident_roles
    DROP CONSTRAINT incident_roles_organisation_id_person_key_fkey,
    ADD CONSTRAINT incident_roles_organisation_id_person_key_fkey
        FOREIGN KEY (organisation_id, person_key) REFERENCES people (organisation_id, key)
        ON UPDATE CASCADE;
ALTER TABLE incident_follow_ups
    DROP CONSTRAINT incident_follow_ups_organisation_id_done_by_fkey,
    ADD CONSTRAINT incident_follow_ups_organisation_id_done_by_fkey
        FOREIGN KEY (organisation_id, done_by) REFERENCES people (organisation_id, key)
        ON UPDATE CASCADE;

-- Timelines stay permanent, except when an account or organisation is deleted.
CREATE OR REPLACE FUNCTION refuse_timeline_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF current_setting('polder.erasing', true) = 'on' THEN
        IF TG_OP = 'DELETE' THEN
            RETURN OLD;
        END IF;
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'timeline entries are never changed or removed';
END;
$$;
