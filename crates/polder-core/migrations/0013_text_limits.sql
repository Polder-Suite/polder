-- The second layer below the types in `domain`: what every product copies from Hub, and
-- what Hub sends to all of them, cannot grow without end.

UPDATE people SET name = left(btrim(name), 100) WHERE char_length(name) > 100;
UPDATE people SET name = left(key, 100) WHERE btrim(name) = '';
UPDATE people SET email = NULL WHERE char_length(email) > 254;

ALTER TABLE people
    ADD CONSTRAINT people_name_length CHECK (char_length(name) BETWEEN 1 AND 100),
    ADD CONSTRAINT people_email_length CHECK (char_length(email) <= 254);
