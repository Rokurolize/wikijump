CREATE TABLE registration_challenge (
    registration_challenge_id BIGSERIAL PRIMARY KEY,
    challenge_hash TEXT NOT NULL UNIQUE,
    answer_hash TEXT NOT NULL,
    proof_hash TEXT UNIQUE,
    failed_attempts INTEGER NOT NULL DEFAULT 0 CHECK (failed_attempts >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL,
    consumed_at TIMESTAMPTZ,
    proof_expires_at TIMESTAMPTZ,
    proof_consumed_at TIMESTAMPTZ,
    created_ip INET NOT NULL
);

CREATE INDEX registration_challenge_created_ip_idx
    ON registration_challenge (created_ip, created_at);

CREATE INDEX registration_challenge_active_proof_idx
    ON registration_challenge (proof_hash)
    WHERE proof_consumed_at IS NULL;
