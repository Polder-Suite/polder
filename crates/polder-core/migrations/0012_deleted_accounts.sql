-- People can delete their account. The person stays as "Deleted person" under a new
-- key, so that the work of their team keeps its history. See `erasure`.

-- Set when the account was deleted.
ALTER TABLE people ADD COLUMN deleted_at timestamptz;

-- The new key reaches everything that refers to a person. Products do the same.
ALTER TABLE tokens
    DROP CONSTRAINT tokens_organisation_id_person_key_fkey,
    ADD CONSTRAINT tokens_organisation_id_person_key_fkey
        FOREIGN KEY (organisation_id, person_key) REFERENCES people (organisation_id, key)
        ON UPDATE CASCADE;

-- Replaces a person key in stored JSON, only below the names that hold people, so that
-- the same text elsewhere, such as in a title, stays.
CREATE FUNCTION rename_person(document jsonb, old_key text, new_key text,
    inside boolean DEFAULT false)
RETURNS jsonb LANGUAGE plpgsql IMMUTABLE AS $$
BEGIN
    CASE jsonb_typeof(document)
        WHEN 'object' THEN
            RETURN (SELECT coalesce(jsonb_object_agg(e.key, rename_person(e.value, old_key,
                    new_key, inside OR e.key IN ('person', 'previous', 'people', 'members',
                        'not_members', 'assignee'))), '{}')
                FROM jsonb_each(document) e);
        WHEN 'array' THEN
            RETURN (SELECT coalesce(jsonb_agg(
                    rename_person(e.value, old_key, new_key, inside) ORDER BY e.number), '[]')
                FROM jsonb_array_elements(document) WITH ORDINALITY AS e (value, number));
        WHEN 'string' THEN
            IF inside AND document #>> '{}' = old_key THEN
                RETURN to_jsonb(new_key);
            END IF;
            RETURN document;
        ELSE
            RETURN document;
    END CASE;
END;
$$;
