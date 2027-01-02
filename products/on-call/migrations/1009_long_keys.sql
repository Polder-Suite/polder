-- An index entry has at most about 2,700 bytes, and a long service with a long dedup_key can
-- be more. Such an alert could not be stored, so the index holds a hash of the key.
DROP INDEX one_open_alert;
CREATE UNIQUE INDEX one_open_alert
    ON alerts (organisation_id, workspace_id, service, md5(dedup_key))
    WHERE status <> 'resolved';
