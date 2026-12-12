CREATE TABLE sessions (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    family_id uuid NOT NULL,
    authenticated_at timestamptz NOT NULL,
    access_hash bytea NOT NULL UNIQUE,
    refresh_hash bytea NOT NULL UNIQUE,
    access_expires_at timestamptz NOT NULL DEFAULT now() + interval '15 minutes',
    refresh_expires_at timestamptz NOT NULL DEFAULT now() + interval '30 days',
    used_at timestamptz,
    revoked_at timestamptz
);
CREATE INDEX sessions_family ON sessions (family_id);
CREATE INDEX sessions_owner ON sessions (account_id);
