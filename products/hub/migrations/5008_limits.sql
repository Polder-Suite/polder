-- Checks the limits that this product names, see `limits` in polder-core.
CREATE TRIGGER limit_workspaces AFTER INSERT ON workspaces REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('workspaces');
