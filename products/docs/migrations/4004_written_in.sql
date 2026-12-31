-- Where a page was when a revision of it was made, so that what was written in a
-- private workspace stays there when the page moves. Empty for what was made before:
-- no workspace was private then.
ALTER TABLE revisions ADD COLUMN written_in text;
