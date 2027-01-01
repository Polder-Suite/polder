-- The second layer below the types in `domain`: what every product copies from Hub, and
-- what Hub sends to all of them, cannot grow without end.

UPDATE people SET name = left(btrim(name), 100) WHERE char_length(name) > 100;
UPDATE people SET name = left(key, 100) WHERE btrim(name) = '';
UPDATE people SET email = NULL WHERE char_length(email) > 254;

ALTER TABLE people
    ADD CONSTRAINT people_name_length CHECK (char_length(name) BETWEEN 1 AND 100),
    ADD CONSTRAINT people_email_length CHECK (char_length(email) <= 254);

-- The part of the id keeps the names apart, because each can be used only once.
UPDATE organisations SET name = left(name, 80) || ' ' || right(id, 12)
WHERE char_length(name) > 100;
UPDATE workspaces SET name = left(name, 100) WHERE char_length(name) > 100;

ALTER TABLE organisations
    -- A product puts a number after the name when it is taken there.
    ADD CONSTRAINT organisations_name_length CHECK (char_length(name) <= 120);
ALTER TABLE workspaces
    ADD CONSTRAINT workspaces_name_length CHECK (char_length(name) <= 100);
