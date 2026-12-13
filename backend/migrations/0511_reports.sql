CREATE TABLE report_runs (
    id uuid PRIMARY KEY,
    owner_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    grant_id uuid NOT NULL REFERENCES entitlements ON DELETE CASCADE,
    area text NOT NULL,
    week date NOT NULL,
    params jsonb NOT NULL,
    params_digest text NOT NULL CHECK (params_digest ~ '^0x[0-9a-f]{64}$'),
    release_id uuid NOT NULL REFERENCES coverage_releases(id),
    methodology_version integer NOT NULL,
    digest text NOT NULL CHECK (digest ~ '^0x[0-9a-f]{64}$'),
    status text NOT NULL CHECK (status IN ('ready', 'expired', 'revoked', 'quarantined')),
    snapshot jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (owner_id, release_id, params_digest)
);

CREATE INDEX report_runs_owner_idx ON report_runs (owner_id, created_at DESC, id DESC);
CREATE INDEX report_runs_grant_idx ON report_runs (grant_id);
