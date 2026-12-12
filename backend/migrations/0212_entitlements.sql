CREATE TABLE entitlements (
    id uuid PRIMARY KEY,
    order_id uuid UNIQUE NOT NULL REFERENCES orders,
    starts_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL CHECK (expires_at=starts_at + interval '720 hours'),
    revoked_at timestamptz
);

CREATE TABLE revenue_events (
    id uuid PRIMARY KEY,
    order_id uuid UNIQUE NOT NULL REFERENCES orders,
    area text NOT NULL,
    week date NOT NULL,
    sku text NOT NULL,
    centavos bigint NOT NULL CHECK (centavos > 0),
    policy_version text NOT NULL,
    confirmed_at timestamptz NOT NULL
);

CREATE FUNCTION reject_revenue_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'Recorded revenue is immutable';
END
$$;

CREATE TRIGGER immutable_revenue BEFORE UPDATE OR DELETE ON revenue_events
    FOR EACH ROW EXECUTE FUNCTION reject_revenue_change();
