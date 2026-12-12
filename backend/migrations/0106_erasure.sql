-- Retain an opaque marker independently of accounts and of restorable backups.
CREATE TABLE erasure_tombstones (
    account_digest text PRIMARY KEY CHECK (account_digest ~ '^[0-9a-f]{64}$'),
    erased_at timestamptz NOT NULL
);
