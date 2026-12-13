CREATE TABLE peer_matches (
    first_reading_id uuid NOT NULL REFERENCES decisions ON DELETE CASCADE,
    second_reading_id uuid NOT NULL REFERENCES decisions ON DELETE CASCADE,
    fields text[] NOT NULL CHECK (cardinality(fields) > 0),
    matched_at timestamptz NOT NULL,
    PRIMARY KEY (first_reading_id,second_reading_id),
    CHECK (first_reading_id < second_reading_id)
);

CREATE INDEX peer_matches_second ON peer_matches(second_reading_id);
