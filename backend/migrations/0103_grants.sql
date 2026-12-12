CREATE TABLE role_grants (
    account_id uuid REFERENCES accounts ON DELETE CASCADE,
    role text CHECK (role IN ('buyer','operator')),
    PRIMARY KEY (account_id, role)
);
CREATE TABLE pilot_enrollments (
    account_id uuid PRIMARY KEY REFERENCES accounts ON DELETE CASCADE,
    slot smallint NOT NULL UNIQUE CHECK (slot BETWEEN 1 AND 100)
);
