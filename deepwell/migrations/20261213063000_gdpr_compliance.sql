ALTER TABLE "user"
    ADD COLUMN analytics_opt_out BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN data_processing_consent_at TIMESTAMPTZ,
    ADD COLUMN privacy_policy_version TEXT CHECK (
        privacy_policy_version IS NULL OR length(privacy_policy_version) <= 64
    );

CREATE TABLE gdpr_request (
    request_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES "user" (user_id),
    request_type TEXT NOT NULL CHECK (request_type IN ('export', 'erasure', 'self_delete')),
    status TEXT NOT NULL CHECK (status IN ('pending', 'completed', 'cancelled')),
    anonymize_revisions BOOLEAN NOT NULL DEFAULT TRUE,
    reason TEXT CHECK (reason IS NULL OR length(reason) <= 500),
    requested_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    completed_at TIMESTAMPTZ,
    summary JSONB NOT NULL DEFAULT '{}'::jsonb
);

CREATE INDEX idx_gdpr_request_user_id
    ON gdpr_request (user_id, requested_at DESC);
