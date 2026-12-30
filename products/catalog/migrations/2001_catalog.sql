CREATE TABLE teams (
    workspace_id text NOT NULL REFERENCES workspaces (id),
    key          text NOT NULL,
    name         text NOT NULL,
    members      text[] NOT NULL,
    version      integer NOT NULL DEFAULT 1,
    PRIMARY KEY (workspace_id, key)
);

-- What people set by hand. An empty field is filled in by a source.
CREATE TABLE services (
    workspace_id text NOT NULL REFERENCES workspaces (id),
    key          text NOT NULL,
    by_hand      boolean NOT NULL,
    name         text,
    description  text,
    owner        text,
    version      integer NOT NULL DEFAULT 1,
    PRIMARY KEY (workspace_id, key),
    FOREIGN KEY (workspace_id, owner) REFERENCES teams (workspace_id, key)
);

-- What each source, such as AWS, last said about a service.
CREATE TABLE service_sources (
    workspace_id text NOT NULL,
    source       text NOT NULL,
    service      text NOT NULL,
    name         text,
    description  text,
    owner        text,
    missing      boolean NOT NULL DEFAULT false,
    seen_at      timestamptz NOT NULL,
    PRIMARY KEY (workspace_id, source, service),
    FOREIGN KEY (workspace_id, service) REFERENCES services (workspace_id, key),
    FOREIGN KEY (workspace_id, owner) REFERENCES teams (workspace_id, key)
);
CREATE INDEX ON service_sources (workspace_id, service);

-- Both combined: people win from machines.
CREATE VIEW service_view AS
SELECT s.workspace_id, s.key, s.version,
       coalesce(s.name, found.name, s.key) AS name,
       coalesce(s.description, found.description) AS description,
       coalesce(s.owner, found.owner) AS owner,
       NOT s.by_hand AND coalesce(found.missing, false) AS missing
FROM services s
LEFT JOIN LATERAL (
    SELECT (array_agg(f.name ORDER BY f.missing, f.source)
                FILTER (WHERE f.name IS NOT NULL))[1] AS name,
           (array_agg(f.description ORDER BY f.missing, f.source)
                FILTER (WHERE f.description IS NOT NULL))[1] AS description,
           (array_agg(f.owner ORDER BY f.missing, f.source)
                FILTER (WHERE f.owner IS NOT NULL))[1] AS owner,
           bool_and(f.missing) AS missing
    FROM service_sources f
    WHERE f.workspace_id = s.workspace_id AND f.service = s.key
) found ON true;

CREATE TABLE dependencies (
    workspace_id text NOT NULL,
    service      text NOT NULL,
    needs        text NOT NULL,
    known_from   text NOT NULL CHECK (known_from IN ('declared', 'traffic')),
    -- The source that saw the traffic. Empty when a person declared it.
    source       text NOT NULL,
    PRIMARY KEY (workspace_id, service, needs, source),
    CHECK (service <> needs),
    CHECK ((known_from = 'declared') = (source = '')),
    FOREIGN KEY (workspace_id, service) REFERENCES services (workspace_id, key),
    FOREIGN KEY (workspace_id, needs) REFERENCES services (workspace_id, key)
);

CREATE TABLE changes (
    id           text PRIMARY KEY,
    workspace_id text NOT NULL,
    service      text NOT NULL,
    at           timestamptz NOT NULL,
    title        text NOT NULL,
    version      text,
    url          text,
    FOREIGN KEY (workspace_id, service) REFERENCES services (workspace_id, key)
);
CREATE INDEX ON changes (workspace_id, at DESC, id DESC);
