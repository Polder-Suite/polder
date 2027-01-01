-- The second layer below the types in `domain` of each feature: text that people and
-- sources send cannot grow without end.

UPDATE teams SET name = left(btrim(name), 100) WHERE char_length(name) > 100;
UPDATE teams SET name = left(key, 100) WHERE btrim(name) = '';

-- Without a name, a source fills it in or the key is the name.
UPDATE items SET name = left(btrim(name), 100) WHERE char_length(name) > 100;
UPDATE items SET name = NULL WHERE btrim(name) = '';
UPDATE items SET description = left(description, 10000) WHERE char_length(description) > 10000;
UPDATE item_sources SET name = left(btrim(name), 100) WHERE char_length(name) > 100;
UPDATE item_sources SET name = NULL WHERE btrim(name) = '';
UPDATE item_sources SET description = left(description, 10000)
    WHERE char_length(description) > 10000;

UPDATE changes SET title = left(title, 1000) WHERE char_length(title) > 1000;
UPDATE changes SET version = left(version, 200) WHERE char_length(version) > 200;
-- Half an address leads nowhere.
UPDATE changes SET url = NULL WHERE char_length(url) > 2000;

ALTER TABLE teams
    ADD CONSTRAINT teams_name_length CHECK (char_length(name) BETWEEN 1 AND 100);
ALTER TABLE items
    ADD CONSTRAINT items_name_length CHECK (char_length(name) BETWEEN 1 AND 100),
    ADD CONSTRAINT items_description_length CHECK (char_length(description) <= 10000);
ALTER TABLE item_sources
    ADD CONSTRAINT item_sources_name_length CHECK (char_length(name) BETWEEN 1 AND 100),
    ADD CONSTRAINT item_sources_description_length CHECK (char_length(description) <= 10000);
ALTER TABLE changes
    ADD CONSTRAINT changes_title_length CHECK (char_length(title) <= 1000),
    ADD CONSTRAINT changes_version_length CHECK (char_length(version) <= 200),
    ADD CONSTRAINT changes_url_length CHECK (char_length(url) <= 2000);
