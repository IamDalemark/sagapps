CREATE TABLE proof_batches (
    batch_id bytea PRIMARY KEY CHECK (octet_length(batch_id)=32 AND batch_id<>decode(repeat('00',32),'hex')),
    decision_day date NOT NULL UNIQUE,
    chain_id bigint NOT NULL CHECK (chain_id>0),
    registry bytea NOT NULL CHECK (octet_length(registry)=20),
    root bytea NOT NULL CHECK (octet_length(root)=32 AND root<>decode(repeat('00',32),'hex')),
    frozen_at timestamptz NOT NULL,
    state text NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting','submitted','confirmed','delayed','halted')),
    transaction_hash bytea CHECK (octet_length(transaction_hash)=32),
    block_hash bytea CHECK (octet_length(block_hash)=32)
);

-- This index survives evidence expiry for outstanding credit reconciliation.
CREATE TABLE proof_references (
    evidence_handle uuid PRIMARY KEY,
    batch_id bytea NOT NULL REFERENCES proof_batches,
    UNIQUE (evidence_handle,batch_id)
);

CREATE TABLE batch_members (
    reading_id uuid PRIMARY KEY REFERENCES verified_facts ON DELETE CASCADE,
    evidence_handle uuid UNIQUE NOT NULL,
    batch_id bytea NOT NULL,
    FOREIGN KEY (evidence_handle,batch_id) REFERENCES proof_references(evidence_handle,batch_id),
    owner_ref bytea NOT NULL UNIQUE CHECK (octet_length(owner_ref)=32),
    salt bytea NOT NULL UNIQUE CHECK (octet_length(salt)=32),
    payload jsonb NOT NULL,
    policy jsonb NOT NULL,
    field_mask smallint NOT NULL CHECK (field_mask BETWEEN 1 AND 31),
    siblings bytea[] NOT NULL,
    expires_at timestamptz NOT NULL
);
CREATE INDEX batch_members_expiry ON batch_members(expires_at);
