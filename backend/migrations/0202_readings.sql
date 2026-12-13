-- Only the local development cells are enabled. Field mode is disabled.
CREATE TABLE pilot_cells (
    cell text PRIMARY KEY,
    policy_version text NOT NULL
);
INSERT INTO pilot_cells VALUES
    ('886875202bfffff','pilot-v1'),('8868752007fffff','pilot-v1'),
    ('8868752039fffff','pilot-v1'),('886875203bfffff','pilot-v1');
CREATE TABLE readings (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    installation_id uuid NOT NULL REFERENCES installations ON DELETE CASCADE,
    captured_at timestamptz NOT NULL,
    received_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    cell text NOT NULL REFERENCES pilot_cells,
    area text NOT NULL,
    carrier text NOT NULL,
    context text NOT NULL,
    band smallint NOT NULL CHECK (band BETWEEN 0 AND 3),
    outcome text NOT NULL,
    digest text NOT NULL,
    payload jsonb NOT NULL,
    signature bytea NOT NULL
);
CREATE INDEX readings_history ON readings(account_id,received_at DESC,id DESC);
CREATE INDEX readings_cohort ON readings(cell,carrier,context,band,captured_at);
