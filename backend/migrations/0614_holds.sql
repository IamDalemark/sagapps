CREATE TABLE reward_holds (
    payout_id bytea PRIMARY KEY CHECK (octet_length(payout_id)=32),
    credits uuid[] NOT NULL CHECK (cardinality(credits)>0),
    state text NOT NULL DEFAULT 'reserved' CHECK(state IN ('reserved','paid','released')),
    detail text,
    CHECK ((state='reserved') = (detail IS NULL))
);

ALTER TABLE reward_credits ADD COLUMN wallet_deadline timestamptz;
UPDATE reward_credits c SET wallet_deadline=e.created_at + interval '720 hours'
FROM ledger_entries e WHERE e.id=coalesce(c.obligation_entry,c.funding_entry);
ALTER TABLE reward_credits ALTER COLUMN wallet_deadline SET DEFAULT clock_timestamp()+interval '720 hours';
CREATE INDEX reward_deadlines ON reward_credits(wallet_deadline) WHERE wallet_deadline IS NOT NULL;

-- A timely link meets the original deadline permanently. Unlinking still
-- blocks settlement, and a late link cannot revive an expired credit.
CREATE FUNCTION reward_wallet_linked() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE reward_credits c SET wallet_deadline=NULL FROM earning_decisions d
    WHERE c.id=d.credit_id AND d.account_id=NEW.account_id AND c.wallet_deadline>statement_timestamp();
    RETURN NEW;
END $$;
CREATE TRIGGER reward_link AFTER INSERT OR UPDATE OF address ON wallet_links
FOR EACH ROW WHEN (NEW.address IS NOT NULL) EXECUTE FUNCTION reward_wallet_linked();

CREATE FUNCTION reward_new_decision() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS(SELECT FROM wallet_links WHERE account_id=NEW.account_id AND address IS NOT NULL) THEN
        UPDATE reward_credits SET wallet_deadline=NULL WHERE id=NEW.credit_id;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER reward_link_at_credit AFTER INSERT ON earning_decisions
FOR EACH ROW WHEN (NEW.credit_id IS NOT NULL) EXECUTE FUNCTION reward_new_decision();
UPDATE reward_credits c SET wallet_deadline=NULL FROM earning_decisions d JOIN wallet_links w USING(account_id)
WHERE c.id=d.credit_id AND w.address IS NOT NULL;

CREATE VIEW reward_states AS
SELECT c.*, CASE WHEN paid.balance_micro_sgp>0 THEN 'paid'
                 WHEN held.balance_micro_sgp>0 THEN 'reserved'
                 WHEN due.balance_micro_sgp>0 THEN 'payable'
                 WHEN waiting.balance_micro_sgp>0 THEN 'awaiting_funding'
                 ELSE 'reversed' END AS status
FROM reward_credits c
LEFT JOIN ledger_accounts paid ON paid.key='paid:'||c.id::text
LEFT JOIN ledger_accounts held ON held.key='reserved:'||c.id::text
LEFT JOIN ledger_accounts due ON due.key='payable:'||c.id::text
LEFT JOIN ledger_accounts waiting ON waiting.key='awaiting:'||c.id::text;
