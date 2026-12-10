CREATE TABLE checkuser_grant (
    grant_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id BIGINT REFERENCES site (site_id) ON DELETE CASCADE,
    user_id BIGINT NOT NULL REFERENCES "user" (user_id) ON DELETE CASCADE,
    granted_by BIGINT NOT NULL REFERENCES "user" (user_id),
    acknowledgment_text TEXT NOT NULL CHECK (length(acknowledgment_text) BETWEEN 10 AND 1000),
    reason TEXT NOT NULL CHECK (length(reason) BETWEEN 5 AND 1000),
    granted_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    revoked_at TIMESTAMPTZ,
    revoked_by BIGINT REFERENCES "user" (user_id)
);

CREATE INDEX idx_checkuser_grant_user_active
    ON checkuser_grant (user_id, site_id)
    WHERE revoked_at IS NULL;

CREATE TABLE checkuser_log (
    log_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id BIGINT REFERENCES site (site_id) ON DELETE CASCADE,
    investigator_id BIGINT NOT NULL REFERENCES "user" (user_id),
    target_type TEXT NOT NULL CHECK (target_type IN ('user', 'ip')),
    target_user_id BIGINT REFERENCES "user" (user_id) ON DELETE SET NULL,
    target_ip_label TEXT CHECK (target_ip_label IS NULL OR length(target_ip_label) <= 128),
    public_reason TEXT NOT NULL CHECK (length(public_reason) BETWEEN 5 AND 1000),
    result_count INTEGER NOT NULL DEFAULT 0 CHECK (result_count >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_checkuser_log_created
    ON checkuser_log (created_at DESC);

CREATE INDEX idx_checkuser_log_site_created
    ON checkuser_log (site_id, created_at DESC);
