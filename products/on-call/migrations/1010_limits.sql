-- Checks the limits that this product names, see `limits` in polder-core.
CREATE TRIGGER limit_schedules AFTER INSERT ON schedules REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('schedules');
CREATE TRIGGER limit_policies AFTER INSERT ON escalation_policies REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('policies');
CREATE TRIGGER limit_overrides AFTER INSERT ON overrides REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('overrides');
CREATE TRIGGER limit_incidents AFTER INSERT ON incidents REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('incidents');
CREATE TRIGGER limit_incident_updates AFTER INSERT ON incident_timeline REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('incident_updates');
CREATE TRIGGER limit_follow_ups AFTER INSERT ON incident_follow_ups REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('follow_ups');

-- To count the events of a day and of a minute, and to delete old ones.
CREATE INDEX events_by_time ON events (organisation_id, received_at);
CREATE INDEX events_by_token ON events (token_id, received_at);
CREATE INDEX events_by_age ON events (received_at);
