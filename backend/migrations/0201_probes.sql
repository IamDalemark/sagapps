CREATE TABLE probe_health (
    sampled_at timestamptz PRIMARY KEY DEFAULT clock_timestamp(),
    elapsed_ms bigint NOT NULL CHECK (elapsed_ms >= 0),
    healthy boolean NOT NULL
);

CREATE TABLE probe_sessions (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    installation_id uuid NOT NULL REFERENCES installations ON DELETE CASCADE,
    consent_revision bigint NOT NULL,
    automatic boolean NOT NULL,
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    pings timestamptz[] NOT NULL DEFAULT '{}' CHECK (cardinality(pings) <= 3),
    downloaded_at timestamptz,
    download_bytes integer CHECK (download_bytes = 524288),
    upload_started_at timestamptz,
    uploaded_at timestamptz,
    upload_bytes integer CHECK (upload_bytes = 131072),
    reading_id uuid UNIQUE,
    CHECK ((downloaded_at IS NULL) = (download_bytes IS NULL)),
    CHECK ((uploaded_at IS NULL) = (upload_bytes IS NULL)),
    CHECK (downloaded_at IS NULL OR cardinality(pings)=3),
    CHECK (upload_started_at IS NULL OR downloaded_at IS NOT NULL),
    CHECK (uploaded_at IS NULL OR upload_started_at IS NOT NULL),
    CHECK (reading_id IS NULL OR uploaded_at IS NOT NULL)
);

CREATE INDEX probe_budget ON probe_sessions (installation_id,started_at DESC);
