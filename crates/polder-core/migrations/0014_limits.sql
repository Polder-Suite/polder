-- How much an organisation can keep, see `limits` in the code. The server fills the table
-- when it starts. Empty means no limits.
CREATE TABLE limits (
    resource  text PRIMARY KEY,
    what      text NOT NULL,
    most      bigint NOT NULL,
    source    text NOT NULL,
    scope     text[] NOT NULL,
    condition text NOT NULL,
    amount    text NOT NULL,
    a_day     boolean NOT NULL
);

-- Refuses new rows that go over the limit with the name in the first argument. A row that is
-- only changed by ON CONFLICT is not new.
CREATE FUNCTION check_limit() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    found_limit limits;
    is_over     boolean;
BEGIN
    SELECT * INTO found_limit FROM limits WHERE resource = TG_ARGV[0];
    IF NOT FOUND THEN
        RETURN NULL;
    END IF;
    EXECUTE format(
        'SELECT EXISTS (
            SELECT 1 FROM (SELECT DISTINCT %1$s FROM added t WHERE %2$s) AS new
            JOIN %3$I t USING (%1$s)
            WHERE %2$s GROUP BY %1$s HAVING %4$s > $1)',
        array_to_string(found_limit.scope, ', '), found_limit.condition, TG_TABLE_NAME,
        found_limit.amount)
    INTO is_over USING found_limit.most;
    IF is_over THEN
        RAISE EXCEPTION USING
            ERRCODE = CASE WHEN found_limit.a_day THEN 'PL429' ELSE 'PL409' END,
            MESSAGE = found_limit.what,
            DETAIL = found_limit.most::text;
    END IF;
    RETURN NULL;
END;
$$;

CREATE INDEX audit_log_by_time ON audit_log (organisation_id, at);

CREATE TRIGGER limit_people AFTER INSERT ON people REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('people');
CREATE TRIGGER limit_tokens AFTER INSERT ON tokens REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('tokens');
CREATE TRIGGER limit_changes AFTER INSERT ON audit_log REFERENCING NEW TABLE AS added
    FOR EACH STATEMENT EXECUTE FUNCTION check_limit('changes');
