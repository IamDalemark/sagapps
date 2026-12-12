CREATE TABLE accounts (
    id uuid PRIMARY KEY,
    email text UNIQUE NOT NULL CHECK (email = lower(btrim(email))),
    password_hash text NOT NULL,
    verified_at timestamptz
);
CREATE TABLE auth_codes (
    account_id uuid REFERENCES accounts ON DELETE CASCADE,
    purpose text CHECK (purpose IN ('verify','reset')),
    digest bytea NOT NULL,
    attempts smallint NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND 5),
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (account_id,purpose)
);
-- Development mail sink, never exposed over HTTP. The binary refuses field mode.
CREATE TABLE local_mail (
    email text NOT NULL,
    purpose text NOT NULL,
    code text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (email,purpose)
);
CREATE TABLE auth_limits (
    bucket bytea PRIMARY KEY,
    attempts int NOT NULL,
    expires_at timestamptz NOT NULL
);
