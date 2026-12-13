CREATE TABLE verified_facts (
    reading_id uuid PRIMARY KEY REFERENCES decisions ON DELETE CASCADE,
    evidence_handle uuid NOT NULL UNIQUE,
    account_id uuid NOT NULL,
    digest text NOT NULL,
    captured_at timestamptz NOT NULL,
    decided_at timestamptz NOT NULL,
    area text NOT NULL,
    week date NOT NULL,
    cell text NOT NULL,
    carrier text NOT NULL,
    band smallint NOT NULL CHECK (band BETWEEN 0 AND 3),
    context text NOT NULL,
    consent_revision bigint NOT NULL CHECK (consent_revision > 0),
    policy_version text NOT NULL,
    field_mask smallint NOT NULL CHECK (field_mask BETWEEN 1 AND 31),
    service_available boolean,
    download_kbps bigint CHECK (download_kbps > 0),
    upload_kbps bigint CHECK (upload_kbps > 0),
    latency_ms integer CHECK (latency_ms >= 0),
    signal_type text,
    signal_dbm smallint,
    CHECK (((field_mask & 1) <> 0) = (service_available IS NOT NULL)),
    CHECK (((field_mask & 2) <> 0) = (download_kbps IS NOT NULL)),
    CHECK (((field_mask & 4) <> 0) = (upload_kbps IS NOT NULL)),
    CHECK (((field_mask & 8) <> 0) = (latency_ms IS NOT NULL)),
    CHECK (((field_mask & 16) <> 0) = (signal_dbm IS NOT NULL)),
    CHECK ((signal_type IS NULL) = (signal_dbm IS NULL))
);

CREATE INDEX verified_facts_area_week ON verified_facts(area,week,captured_at,reading_id);

-- Revisit corroborated pending decisions made before facts were available.
UPDATE outbox_deliveries d
SET completed_at=NULL, available_at=clock_timestamp()
FROM outbox_events e
JOIN decisions decision ON decision.reading_id::text=e.business_key
WHERE d.event_id=e.id AND d.consumer='verification' AND d.completed_at IS NOT NULL
  AND e.topic='ReadingAccepted' AND decision.state='pending' AND decision.deadline>clock_timestamp()
  AND EXISTS (
      SELECT FROM peer_matches m
      WHERE m.first_reading_id=decision.reading_id OR m.second_reading_id=decision.reading_id
  );
