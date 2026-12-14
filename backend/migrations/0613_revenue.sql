CREATE TABLE revenue_pools (
    event_id uuid PRIMARY KEY REFERENCES revenue_events,
    allocation_micro_sgp bigint NOT NULL CHECK (allocation_micro_sgp IN (100000000,400000000)),
    pool_micro_sgp bigint NOT NULL CHECK (pool_micro_sgp = allocation_micro_sgp / 5),
    unallocated_micro_sgp bigint NOT NULL CHECK (unallocated_micro_sgp IN (0,pool_micro_sgp))
);

ALTER TABLE earning_decisions
    DROP CONSTRAINT earning_decisions_kind_check,
    DROP CONSTRAINT earning_decisions_evidence_handle_kind_key,
    ADD COLUMN revenue_event_id uuid REFERENCES revenue_pools,
    ADD CHECK (kind IN ('base','bonus','revenue')),
    ADD CHECK ((kind='revenue') = (revenue_event_id IS NOT NULL)),
    ADD UNIQUE (revenue_event_id, account_id);
CREATE UNIQUE INDEX reading_award_once ON earning_decisions(evidence_handle,kind)
    WHERE revenue_event_id IS NULL;
