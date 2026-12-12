CREATE TABLE installations (
    id uuid PRIMARY KEY,
    account_id uuid NOT NULL REFERENCES accounts ON DELETE CASCADE,
    public_key bytea UNIQUE NOT NULL CHECK (octet_length(public_key)=33)
);
CREATE TABLE consent_revisions (
    account_id uuid REFERENCES accounts ON DELETE CASCADE,
    revision bigint NOT NULL CHECK (revision > 0),
    manual boolean NOT NULL,
    background boolean NOT NULL,
    probes boolean NOT NULL,
    policy_version text NOT NULL,
    recorded_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY(account_id,revision),
    CHECK (NOT background OR manual),
    CHECK (NOT probes OR background)
);
