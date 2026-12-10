CREATE TABLE message_warrant (
    message_warrant_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    revoked_at TIMESTAMP WITH TIME ZONE,
    expires_at TIMESTAMP WITH TIME ZONE NOT NULL,
    issued_by_user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    revoked_by_user_id BIGINT REFERENCES known_user(user_id),
    disciplinary_item_id BIGINT REFERENCES moderation_review_item(review_item_id),
    disciplinary_reference TEXT NOT NULL CHECK (length(btrim(disciplinary_reference)) > 0),
    reason TEXT NOT NULL CHECK (length(btrim(reason)) > 0),
    target_user_id BIGINT REFERENCES known_user(user_id),
    counterparty_user_id BIGINT REFERENCES known_user(user_id),
    target_record_id TEXT REFERENCES message_record(external_id),
    window_start TIMESTAMP WITH TIME ZONE,
    window_end TIMESTAMP WITH TIME ZONE,
    matched_message_count BIGINT NOT NULL DEFAULT 0,
    execution_count BIGINT NOT NULL DEFAULT 0,
    last_executed_at TIMESTAMP WITH TIME ZONE,
    CHECK (target_user_id IS NOT NULL OR target_record_id IS NOT NULL),
    CHECK (window_start IS NULL OR window_end IS NULL OR window_start <= window_end)
);

CREATE TABLE message_warrant_log (
    message_warrant_log_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    message_warrant_id BIGINT NOT NULL REFERENCES message_warrant(message_warrant_id),
    actor_user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    action TEXT NOT NULL CHECK (action IN ('created', 'executed', 'revoked')),
    conditions_summary JSONB NOT NULL,
    matched_message_count BIGINT NOT NULL DEFAULT 0
);

CREATE INDEX message_warrant_log_created_idx
    ON message_warrant_log (created_at DESC, message_warrant_log_id DESC);
