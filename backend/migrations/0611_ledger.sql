CREATE TABLE ledger_accounts (
    key text PRIMARY KEY CHECK (key <> ''),
    balance_micro_sgp bigint NOT NULL DEFAULT 0,
    CHECK (
        CASE WHEN key IN ('issuance', 'obligations')
             THEN balance_micro_sgp BETWEEN -9223372036854775807 AND 0
             ELSE balance_micro_sgp >= 0 END
    )
);

-- Each entry has two equal legs. The balances are updated in the same statement.
CREATE TABLE ledger_entries (
    id uuid PRIMARY KEY,
    source_key text UNIQUE NOT NULL CHECK (btrim(source_key) <> ''),
    debit text NOT NULL REFERENCES ledger_accounts,
    credit text NOT NULL REFERENCES ledger_accounts,
    amount_micro_sgp bigint NOT NULL CHECK (amount_micro_sgp > 0),
    corrects uuid UNIQUE REFERENCES ledger_entries,
    reason text,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    CHECK (debit <> credit),
    CHECK (
        (corrects IS NULL AND reason IS NULL)
        OR (corrects IS NOT NULL AND reason IS NOT NULL AND btrim(reason) <> '')
    )
);

CREATE FUNCTION apply_ledger_entry() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.corrects IS NOT NULL AND NOT EXISTS (
        SELECT FROM ledger_entries WHERE id = NEW.corrects
            AND corrects IS NULL AND source_key NOT LIKE 'clear-obligation/%'
            AND debit = NEW.credit AND credit = NEW.debit
            AND amount_micro_sgp = NEW.amount_micro_sgp
    ) THEN
        RAISE EXCEPTION 'Invalid ledger correction' USING ERRCODE = '23514';
    END IF;
    PERFORM key FROM ledger_accounts
        WHERE key IN (NEW.debit, NEW.credit) ORDER BY key FOR NO KEY UPDATE;
    UPDATE ledger_accounts SET balance_micro_sgp = balance_micro_sgp +
        CASE WHEN key = NEW.debit THEN -NEW.amount_micro_sgp ELSE NEW.amount_micro_sgp END
        WHERE key IN (NEW.debit, NEW.credit);
    RETURN NEW;
END
$$;

CREATE TRIGGER apply_ledger_entry AFTER INSERT ON ledger_entries
    FOR EACH ROW EXECUTE FUNCTION apply_ledger_entry();

CREATE FUNCTION reject_ledger_edit() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'Ledger entries are append-only' USING ERRCODE = '23514';
END
$$;

CREATE TRIGGER reject_ledger_edit BEFORE UPDATE OR DELETE OR TRUNCATE ON ledger_entries
    FOR EACH STATEMENT EXECUTE FUNCTION reject_ledger_edit();

CREATE TABLE reward_credits (
    id uuid PRIMARY KEY,
    source_key text UNIQUE NOT NULL,
    budget text NOT NULL REFERENCES ledger_accounts CHECK (budget LIKE 'budget:%'),
    amount_micro_sgp bigint NOT NULL CHECK (amount_micro_sgp > 0),
    obligation_entry uuid REFERENCES ledger_entries,
    funding_entry uuid REFERENCES ledger_entries,
    CHECK (obligation_entry IS NOT NULL OR funding_entry IS NOT NULL)
);
