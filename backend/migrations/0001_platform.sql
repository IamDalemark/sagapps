CREATE TABLE operator_audit (
    id uuid PRIMARY KEY,
    actor_id uuid,
    action text NOT NULL CHECK (action <> ''),
    reason text NOT NULL CHECK (reason <> ''),
    policy_version text,
    recorded_at timestamptz NOT NULL DEFAULT now()
);
