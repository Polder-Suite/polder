-- A page can have an emoji in front of its title. Revisions keep it too.

ALTER TABLE pages ADD COLUMN emoji text;
ALTER TABLE revisions ADD COLUMN emoji text;
