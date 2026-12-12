-- Fail closed until the operator enables the area and specific released weeks.
CREATE TABLE sales_areas (
    area text PRIMARY KEY,
    enabled boolean NOT NULL DEFAULT false,
    policy_version text NOT NULL CHECK (policy_version <> '')
);

CREATE TABLE sales_catalog (
    area text NOT NULL REFERENCES sales_areas,
    week date NOT NULL CHECK (EXTRACT(isodow FROM week)=1),
    released_at timestamptz,
    enabled boolean NOT NULL DEFAULT false,
    PRIMARY KEY (area,week)
);

CREATE TABLE orders (
    id uuid PRIMARY KEY,
    buyer_id uuid REFERENCES accounts ON DELETE SET NULL,
    sku text NOT NULL CHECK (sku IN ('area-week','area-pass')),
    area text NOT NULL,
    week date NOT NULL,
    centavos bigint NOT NULL CHECK (centavos > 0),
    policy_version text NOT NULL,
    quoted_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL CHECK (expires_at = quoted_at + interval '10 minutes'),
    status text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','confirmed','failed')),
    FOREIGN KEY (area,week) REFERENCES sales_catalog
);

CREATE INDEX orders_buyer_history ON orders (buyer_id,quoted_at DESC,id DESC);
