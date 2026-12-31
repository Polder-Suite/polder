-- Whoever was paged for an alert can see and handle it, whatever their workspaces are.
CREATE INDEX ON pages (alert_id, person_key);
