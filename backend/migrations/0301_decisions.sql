CREATE TABLE decisions (
    reading_id uuid PRIMARY KEY REFERENCES readings ON DELETE CASCADE,
    state text NOT NULL CHECK (state IN ('pending','flagged','rejected','verified','expired')),
    reason text NOT NULL CHECK (reason <> ''),
    deadline timestamptz NOT NULL,
    revision bigint NOT NULL CHECK (revision > 0),
    decided_at timestamptz NOT NULL
);

CREATE INDEX decisions_deadline ON decisions(deadline) WHERE state IN ('pending','flagged');

CREATE TABLE decision_history (
    reading_id uuid NOT NULL REFERENCES decisions ON DELETE CASCADE,
    revision bigint NOT NULL CHECK (revision > 0),
    state text NOT NULL CHECK (state IN ('pending','flagged','rejected','verified','expired')),
    reason text NOT NULL CHECK (reason <> ''),
    decided_at timestamptz NOT NULL,
    PRIMARY KEY (reading_id,revision)
);
