-- A person who deletes their account gets a new key. See `polder_core::erasure`.

ALTER TABLE pages
    DROP CONSTRAINT pages_organisation_id_created_by_fkey,
    ADD CONSTRAINT pages_organisation_id_created_by_fkey
        FOREIGN KEY (organisation_id, created_by) REFERENCES people (organisation_id, key)
        ON UPDATE CASCADE,
    DROP CONSTRAINT pages_organisation_id_updated_by_fkey,
    ADD CONSTRAINT pages_organisation_id_updated_by_fkey
        FOREIGN KEY (organisation_id, updated_by) REFERENCES people (organisation_id, key)
        ON UPDATE CASCADE;

-- History stays permanent, except when an account or organisation is deleted.
CREATE OR REPLACE FUNCTION refuse_history_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF current_setting('polder.erasing', true) = 'on' THEN
        IF TG_OP = 'DELETE' THEN
            RETURN OLD;
        END IF;
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'history is never changed or removed';
END;
$$;
