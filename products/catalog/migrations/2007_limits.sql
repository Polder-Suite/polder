-- Checks the limits that this product names, see `limits` in polder-core.
CREATE TRIGGER limit_items AFTER INSERT ON items REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('items');
CREATE TRIGGER limit_item_sources AFTER INSERT ON item_sources REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('item_sources');
CREATE TRIGGER limit_relations AFTER INSERT ON relations REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('relations');
CREATE TRIGGER limit_teams AFTER INSERT ON teams REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('teams');
CREATE TRIGGER limit_change_records AFTER INSERT ON changes REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('change_records');
