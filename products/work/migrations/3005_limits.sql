-- Checks the limits that this product names, see `limits` in polder-core.
CREATE TRIGGER limit_projects AFTER INSERT ON projects REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('projects');
CREATE TRIGGER limit_items AFTER INSERT ON items REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('items');
CREATE TRIGGER limit_comments AFTER INSERT ON comments REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('comments');
CREATE TRIGGER limit_cycles AFTER INSERT ON cycles REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('cycles');
