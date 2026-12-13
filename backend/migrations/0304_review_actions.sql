CREATE TABLE review_actions (
    id uuid PRIMARY KEY,
    reading_id uuid NOT NULL REFERENCES decisions ON DELETE CASCADE,
    reviewer_id uuid REFERENCES accounts ON DELETE SET NULL,
    previous_revision bigint NOT NULL CHECK (previous_revision > 0),
    disposition text NOT NULL CHECK (disposition IN ('clear','reject')),
    reason text NOT NULL CHECK (char_length(reason) BETWEEN 1 AND 500),
    acted_at timestamptz NOT NULL,
    UNIQUE (reading_id, previous_revision)
);

CREATE TABLE verification_incidents (
    id uuid PRIMARY KEY,
    evidence_handle uuid NOT NULL UNIQUE,
    reviewer_id uuid REFERENCES accounts ON DELETE SET NULL,
    area text NOT NULL,
    week date NOT NULL,
    reason text NOT NULL CHECK (char_length(reason) BETWEEN 1 AND 500),
    opened_at timestamptz NOT NULL
);
CREATE INDEX verification_incidents_area_week ON verification_incidents(area, week);
