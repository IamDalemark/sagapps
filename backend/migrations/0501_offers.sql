CREATE TABLE bounty_exclusions (
    cell text PRIMARY KEY REFERENCES pilot_cells,
    reason text NOT NULL CHECK (btrim(reason) <> ''),
    actor_id uuid REFERENCES accounts ON DELETE SET NULL,
    excluded_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE TABLE bounty_budgets (
    id text PRIMARY KEY CHECK (id <> ''),
    funded_micro_sgp bigint NOT NULL CHECK (funded_micro_sgp >= 0),
    reserved_micro_sgp bigint NOT NULL DEFAULT 0 CHECK (reserved_micro_sgp >= 0),
    committed_micro_sgp bigint NOT NULL DEFAULT 0 CHECK (committed_micro_sgp >= 0),
    updated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (reserved_micro_sgp + committed_micro_sgp <= funded_micro_sgp)
);

INSERT INTO bounty_budgets (id, funded_micro_sgp) VALUES ('pilot-v1', 0);

CREATE TABLE offers (
    id uuid PRIMARY KEY,
    cell text NOT NULL REFERENCES pilot_cells,
    area text NOT NULL,
    carrier text NOT NULL CHECK (carrier IN ('Globe', 'Smart', 'DITO')),
    policy_version text NOT NULL CHECK (policy_version <> ''),
    bonus_micro_sgp bigint NOT NULL CHECK (bonus_micro_sgp > 0),
    funding_ceiling_micro_sgp bigint NOT NULL CHECK (funding_ceiling_micro_sgp > 0),
    eligible_modalities text[] NOT NULL DEFAULT ARRAY['no_service', 'measured', 'signal_only'],
    starts_at timestamptz NOT NULL,
    ends_at timestamptz NOT NULL CHECK (ends_at > starts_at),
    effective_closed_at timestamptz CHECK (
        effective_closed_at IS NULL
        OR (effective_closed_at >= starts_at AND effective_closed_at <= ends_at)
    ),
    close_reason text,
    closed_by uuid REFERENCES accounts ON DELETE SET NULL,
    baseline_week date REFERENCES coverage_releases(week),
    created_by uuid REFERENCES accounts ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX offers_cell_carrier_window ON offers (cell, carrier, starts_at, ends_at);
CREATE INDEX offers_area_window ON offers (area, starts_at, ends_at);

CREATE TABLE offer_rosters (
    offer_id uuid NOT NULL REFERENCES offers ON DELETE CASCADE,
    account_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    slot smallint NOT NULL CHECK (slot BETWEEN 1 AND 100),
    PRIMARY KEY (offer_id, account_id)
);

CREATE TABLE bonus_reservations (
    offer_id uuid PRIMARY KEY REFERENCES offers ON DELETE CASCADE,
    budget_id text NOT NULL REFERENCES bounty_budgets,
    reserved_micro_sgp bigint NOT NULL CHECK (reserved_micro_sgp > 0),
    matched_micro_sgp bigint NOT NULL DEFAULT 0 CHECK (matched_micro_sgp >= 0),
    forfeited_micro_sgp bigint NOT NULL DEFAULT 0 CHECK (forfeited_micro_sgp >= 0),
    released_micro_sgp bigint NOT NULL DEFAULT 0 CHECK (released_micro_sgp >= 0),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    released_at timestamptz,
    CHECK (matched_micro_sgp + released_micro_sgp <= reserved_micro_sgp),
    CHECK (forfeited_micro_sgp <= matched_micro_sgp)
);

CREATE TABLE offer_matches (
    offer_id uuid NOT NULL REFERENCES offers ON DELETE RESTRICT,
    account_digest text NOT NULL CHECK (account_digest ~ '^[0-9a-f]{64}$'),
    account_id uuid,
    reading_id uuid NOT NULL UNIQUE,
    amount_micro_sgp bigint NOT NULL CHECK (amount_micro_sgp > 0),
    policy_version text NOT NULL CHECK (policy_version <> ''),
    matched_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    forfeited_at timestamptz,
    PRIMARY KEY (offer_id, account_digest),
    UNIQUE (offer_id, account_id)
);

CREATE TABLE bonus_evaluations (
    reading_id uuid PRIMARY KEY,
    outcome text NOT NULL CHECK (outcome IN ('none', 'matched')),
    offer_id uuid REFERENCES offers,
    amount_micro_sgp bigint NOT NULL DEFAULT 0 CHECK (amount_micro_sgp >= 0),
    policy_version text NOT NULL CHECK (policy_version <> ''),
    reason text NOT NULL CHECK (reason <> ''),
    evaluated_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (
        (outcome = 'matched' AND offer_id IS NOT NULL AND amount_micro_sgp > 0)
        OR (outcome = 'none' AND offer_id IS NULL AND amount_micro_sgp = 0)
    )
);
