CREATE TABLE reward_inputs (
    reading_id uuid PRIMARY KEY REFERENCES verified_facts ON DELETE CASCADE,
    verified boolean NOT NULL,
    bonus_evaluated boolean NOT NULL
);

CREATE TABLE daily_limits (
    account_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    day date NOT NULL,
    slot smallint NOT NULL CHECK (slot BETWEEN 1 AND 4),
    cell text NOT NULL,
    carrier text NOT NULL,
    band smallint NOT NULL CHECK (band BETWEEN 0 AND 3),
    PRIMARY KEY (account_id, day, slot),
    UNIQUE (account_id, day, cell, carrier, band)
);

CREATE TABLE earning_decisions (
    sequence bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    evidence_handle uuid NOT NULL,
    reading_id uuid REFERENCES verified_facts ON DELETE SET NULL,
    account_id uuid REFERENCES accounts ON DELETE SET NULL,
    offer_id uuid REFERENCES offers,
    week date NOT NULL,
    kind text NOT NULL CHECK (kind IN ('base', 'bonus')),
    reason text NOT NULL CHECK (reason <> ''),
    policy_version text NOT NULL CHECK (policy_version <> ''),
    credit_id uuid UNIQUE REFERENCES reward_credits,
    UNIQUE (evidence_handle, kind),
    UNIQUE (offer_id, account_id),
    CHECK ((kind = 'bonus') = (offer_id IS NOT NULL))
);
CREATE INDEX earning_decisions_reading ON earning_decisions(reading_id);
CREATE INDEX earning_decisions_account ON earning_decisions(account_id, sequence);
