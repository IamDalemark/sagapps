CREATE TABLE coverage_releases (
    week date PRIMARY KEY CHECK (extract(isodow FROM week)=1),
    id uuid UNIQUE NOT NULL,
    version integer NOT NULL,
    method text NOT NULL,
    cutoff timestamptz NOT NULL,
    generated_at timestamptz NOT NULL,
    digest text NOT NULL,
    delayed boolean NOT NULL,
    quarantined boolean NOT NULL DEFAULT false
);
CREATE TABLE slice_metrics (
    week date REFERENCES coverage_releases,
    area text,
    snapshot jsonb NOT NULL,
    PRIMARY KEY (week,area)
);
-- Only sampled pairs need storing. Absence includes empty and sparse cells.
CREATE TABLE sampling_gaps (
    week date REFERENCES coverage_releases,
    cell text,
    carrier text,
    PRIMARY KEY (week,cell,carrier)
);
