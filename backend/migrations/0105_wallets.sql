CREATE TABLE wallet_challenges (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    session_id uuid NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    address text NOT NULL CHECK (address ~ '^0x[0-9a-fA-F]{40}$'),
    issued_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX wallet_challenges_owner ON wallet_challenges (account_id);

-- An unlink clears the address but preserves the version used by settlement.
CREATE TABLE wallet_links (
    account_id uuid PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    address text CHECK (address ~ '^0x[0-9a-fA-F]{40}$'),
    version bigint NOT NULL CHECK (version > 0)
);

CREATE UNIQUE INDEX wallet_links_one_owner ON wallet_links (lower(address));
