-- The second layer below the types in the code: the names of schedules and policies had
-- no limit. A schedule keeps its name inside its rotation.

UPDATE schedules SET rotation = jsonb_set(rotation, '{name}',
    to_jsonb(btrim(left(btrim(rotation ->> 'name'), 100))))
WHERE char_length(rotation ->> 'name') > 100;
UPDATE schedules SET rotation = jsonb_set(rotation, '{name}', to_jsonb(left(id, 100)))
WHERE btrim(rotation ->> 'name') = '';
UPDATE escalation_policies SET name = btrim(left(btrim(name), 100)) WHERE char_length(name) > 100;
UPDATE escalation_policies SET name = left(id, 100) WHERE btrim(name) = '';

ALTER TABLE schedules ADD CONSTRAINT schedules_name_length
    CHECK (char_length(rotation ->> 'name') BETWEEN 1 AND 100);
ALTER TABLE escalation_policies ADD CONSTRAINT escalation_policies_name_length
    CHECK (char_length(name) BETWEEN 1 AND 100);
