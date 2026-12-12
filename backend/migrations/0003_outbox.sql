CREATE TABLE outbox_events (
    id uuid PRIMARY KEY,
    topic text NOT NULL CHECK (topic <> ''),
    business_key text NOT NULL CHECK (business_key <> ''),
    payload jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (topic, business_key)
);

CREATE INDEX outbox_event_order ON outbox_events (topic, created_at, id);

-- One row represents both lease ownership and the durable consumer checkpoint.
CREATE TABLE outbox_deliveries (
    event_id uuid NOT NULL REFERENCES outbox_events (id),
    consumer text NOT NULL CHECK (consumer <> ''),
    lease_id uuid,
    available_at timestamptz NOT NULL,
    failures smallint NOT NULL DEFAULT 0 CHECK (failures BETWEEN 0 AND 5),
    completed_at timestamptz,
    PRIMARY KEY (event_id, consumer),
    CHECK (lease_id IS NULL OR (completed_at IS NULL AND failures < 5))
);

CREATE INDEX outbox_alerts ON outbox_deliveries (event_id) WHERE failures = 5;
