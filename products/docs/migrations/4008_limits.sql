-- Checks the limits that this product names, see `limits` in polder-core.

-- So that adding up the text of an organisation does not read it.
ALTER TABLE revisions ADD COLUMN body_size integer GENERATED ALWAYS AS (octet_length(body)) STORED;
CREATE INDEX revisions_by_size ON revisions (organisation_id, body_size);
CREATE INDEX revisions_by_time ON revisions (organisation_id, at);

CREATE TRIGGER limit_collections AFTER INSERT ON collections REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('collections');
CREATE TRIGGER limit_pages AFTER INSERT ON pages REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('pages');
CREATE TRIGGER limit_suggestions AFTER INSERT ON suggestions REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('suggestions');
CREATE TRIGGER limit_text AFTER INSERT ON revisions REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('text');
CREATE TRIGGER limit_page_changes AFTER INSERT ON revisions REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('page_changes');
