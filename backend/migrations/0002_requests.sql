-- Keep business references independent of the short-lived response.
CREATE TABLE mutation_requests (
    caller_id uuid NOT NULL,
    key_hash bytea NOT NULL CHECK (octet_length(key_hash) = 32),
    request_digest bytea NOT NULL CHECK (octet_length(request_digest) = 32),
    resource_id uuid NOT NULL,
    response jsonb,
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (caller_id, key_hash)
);

CREATE INDEX mutation_response_expiry ON mutation_requests (created_at)
    WHERE response IS NOT NULL;
