CREATE TABLE login_history (
    login_history_id BIGSERIAL PRIMARY KEY,
    user_id BIGINT REFERENCES "user"(user_id) ON DELETE CASCADE,
    attempted_identifier TEXT,
    outcome TEXT NOT NULL CHECK (
        outcome IN (
            'succeeded',
            'mfa_required',
            'failed_password',
            'failed_mfa',
            'rate_limited',
            'unverified_email'
        )
    ),
    session_token TEXT REFERENCES session(session_token) ON DELETE SET NULL,
    ip_address INET NOT NULL,
    user_agent TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX login_history_user_created_idx
    ON login_history (user_id, created_at DESC)
    WHERE user_id IS NOT NULL;

CREATE INDEX login_history_session_token_idx
    ON login_history (session_token)
    WHERE session_token IS NOT NULL;
