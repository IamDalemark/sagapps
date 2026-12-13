ALTER TABLE proof_batches
    ADD COLUMN check_after timestamptz NOT NULL DEFAULT now(),
    ADD COLUMN lease_id uuid,
    ADD COLUMN failures integer NOT NULL DEFAULT 0,
    ADD COLUMN block_number bigint,
    ADD COLUMN finality_method text CHECK (finality_method IN ('finalized','provisional_12')),
    ADD COLUMN pause_writes boolean NOT NULL DEFAULT false;
CREATE INDEX proof_checks ON proof_batches(check_after) WHERE state<>'halted';

CREATE TABLE anchor_attempts (
    id uuid PRIMARY KEY,
    batch_id bytea NOT NULL REFERENCES proof_batches,
    started_at timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz,
    outcome text,
    transaction_hash bytea,
    block_hash bytea,
    finality_method text
);
