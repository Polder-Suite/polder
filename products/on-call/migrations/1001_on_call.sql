CREATE TABLE schedules (
    workspace_id text NOT NULL REFERENCES workspaces (id),
    id           text NOT NULL,
    rotation     jsonb NOT NULL,
    version      integer NOT NULL DEFAULT 1,
    PRIMARY KEY (workspace_id, id)
);

CREATE TABLE overrides (
    -- Sorts by creation, because the last override wins.
    number       bigint GENERATED ALWAYS AS IDENTITY,
    id           text PRIMARY KEY,
    workspace_id text NOT NULL,
    schedule_id  text NOT NULL,
    person_key   text NOT NULL,
    starts_at    timestamptz NOT NULL,
    ends_at      timestamptz NOT NULL,
    CHECK (starts_at < ends_at),
    FOREIGN KEY (workspace_id, schedule_id) REFERENCES schedules (workspace_id, id),
    FOREIGN KEY (workspace_id, person_key) REFERENCES people (workspace_id, key)
);
CREATE INDEX ON overrides (workspace_id, schedule_id, ends_at);

CREATE TABLE escalation_policies (
    workspace_id text NOT NULL REFERENCES workspaces (id),
    id           text NOT NULL,
    name         text NOT NULL,
    steps        jsonb NOT NULL,
    is_default   boolean NOT NULL,
    version      integer NOT NULL DEFAULT 1,
    PRIMARY KEY (workspace_id, id)
);
CREATE UNIQUE INDEX one_default_policy ON escalation_policies (workspace_id) WHERE is_default;

-- Which policy handles a service. Other services go to the default policy.
CREATE TABLE service_policies (
    workspace_id text NOT NULL,
    service      text NOT NULL,
    policy_id    text NOT NULL,
    PRIMARY KEY (workspace_id, service),
    FOREIGN KEY (workspace_id, policy_id) REFERENCES escalation_policies (workspace_id, id)
);

CREATE TABLE alerts (
    id              text PRIMARY KEY,
    workspace_id    text NOT NULL REFERENCES workspaces (id),
    service         text NOT NULL,
    dedup_key       text NOT NULL,
    status          text NOT NULL CHECK (status IN ('triggered', 'acknowledged', 'resolved')),
    severity        smallint NOT NULL,
    title           text NOT NULL,
    details         jsonb NOT NULL,
    links           text[] NOT NULL,
    event_count     integer NOT NULL DEFAULT 1,
    triggered_at    timestamptz NOT NULL,
    acknowledged_at timestamptz,
    acknowledged_by text,
    resolved_at     timestamptz,
    -- A copy, so that changing a policy does not affect an alert that is running.
    steps           jsonb NOT NULL,
    steps_start_at  timestamptz NOT NULL,
    next_step       integer NOT NULL DEFAULT 0,
    -- Empty when there is nothing left to do.
    next_step_at    timestamptz,
    FOREIGN KEY (workspace_id, acknowledged_by) REFERENCES people (workspace_id, key),
    CHECK (next_step_at IS NULL OR status = 'triggered')
);
CREATE UNIQUE INDEX one_open_alert ON alerts (workspace_id, service, dedup_key)
    WHERE status <> 'resolved';
CREATE INDEX ON alerts (workspace_id, id);
CREATE INDEX alerts_due ON alerts (next_step_at) WHERE next_step_at IS NOT NULL;

CREATE TABLE events (
    id           text PRIMARY KEY,
    workspace_id text NOT NULL REFERENCES workspaces (id),
    token_id     text NOT NULL REFERENCES tokens (id),
    received_at  timestamptz NOT NULL,
    event        jsonb NOT NULL,
    result       text NOT NULL,
    alert_id     text REFERENCES alerts (id)
);
CREATE INDEX ON events (workspace_id, id);

CREATE TABLE alert_timeline (
    id         bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    alert_id   text NOT NULL REFERENCES alerts (id),
    at         timestamptz NOT NULL,
    kind       text NOT NULL,
    person_key text,
    details    jsonb NOT NULL
);
CREATE INDEX ON alert_timeline (alert_id, id);

-- Pages that must be delivered. Nothing delivers them yet.
CREATE TABLE pages (
    id           text PRIMARY KEY,
    workspace_id text NOT NULL,
    alert_id     text NOT NULL REFERENCES alerts (id),
    step         integer NOT NULL,
    person_key   text NOT NULL,
    notify       jsonb NOT NULL,
    created_at   timestamptz NOT NULL,
    delivered_at timestamptz,
    FOREIGN KEY (workspace_id, person_key) REFERENCES people (workspace_id, key)
);
CREATE INDEX pages_waiting ON pages (id) WHERE delivered_at IS NULL;
